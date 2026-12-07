//! Sprig against Dear ImGui and egui, scene by scene: the same UI built in each, timed frame by frame on the CPU.
//!
//! ```text
//! cargo run --release                  # every scene, a markdown table on stdout
//! cargo run --release -- --json out.json
//! cargo run --release -- --scene hover # one scene
//! cargo run --release -- --library sprig --repeat 10 # one library, ten times the frames (for a profiler)
//! cargo run --release -- --smoke       # a few frames of each, to check they run; no timings
//! ```
//!
//! Timings belong to CI runners: a developer machine's numbers say more about the machine than the code.

mod egui_scenes;
mod imgui_scenes;
mod scenes;
mod sprig_scenes;
mod upload;

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use scenes::{Library, SCENES, STARTUP_BUDGET_US, Scene};

/// Counts heap allocations, to report them per frame.
struct Counting;

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

// SAFETY: forwards to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// How many frames to run.
#[derive(Clone, Copy, Debug)]
pub struct Frames {
    pub warmup: usize,
    pub timed: usize,
}

/// One library's result in one scene.
#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub median_us: f64,
    pub p99_us: f64,
    pub allocations: f64,
    /// Bytes of geometry the frame produced for the GPU: vertices and indices, or what Sprig uploaded.
    pub bytes: f64,
}

/// Runs `frame` for `frames` and summarizes it. `frame` gets the frame number and returns the bytes it produced.
/// The immediate mode libraries' uploads are submitted after each frame, as Sprig's are.
pub fn measure(frames: Frames, frame: impl FnMut(usize) -> u64) -> Stats {
    measure_with(frames, frame, upload::submit)
}

/// [`measure`] for starts: each frame uploads with no staging memory or buffers yet, as Sprig's starts do with a
/// new renderer each.
pub fn measure_cold(frames: Frames, frame: impl FnMut(usize) -> u64) -> Stats {
    measure_with(frames, frame, || {
        upload::submit();
        upload::fresh();
    })
}

/// [`measure`], calling `after` after each frame, untimed and uncounted: the host's part of a frame, such as
/// submitting to the GPU.
pub fn measure_with(frames: Frames, mut frame: impl FnMut(usize) -> u64, mut after: impl FnMut()) -> Stats {
    for i in 0..frames.warmup {
        frame(i);
        after();
    }
    let mut times = Vec::with_capacity(frames.timed);
    let mut bytes = 0u64;
    let mut allocations = 0;
    for i in 0..frames.timed {
        let before = ALLOCATIONS.load(Ordering::Relaxed);
        let start = Instant::now();
        bytes += frame(frames.warmup + i);
        times.push(start.elapsed().as_secs_f64() * 1e6);
        allocations += ALLOCATIONS.load(Ordering::Relaxed) - before;
        after();
    }
    times.sort_by(f64::total_cmp);
    let n = times.len().max(1);
    Stats {
        median_us: times.get(n / 2).copied().unwrap_or(0.0),
        p99_us: times.get((n * 99 / 100).min(n - 1)).copied().unwrap_or(0.0),
        allocations: allocations as f64 / n as f64,
        bytes: bytes as f64 / n as f64,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let smoke = args.iter().any(|a| a == "--smoke");
    let json = args
        .iter()
        .position(|a| a == "--json")
        .and_then(|i| args.get(i + 1).cloned());
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let only = value("--scene");
    let library_only = value("--library");
    let repeat: usize = value("--repeat").and_then(|r| r.parse().ok()).unwrap_or(1).max(1);

    let gpu = sprig_wgpu::headless_device();
    upload::init(gpu.clone());
    eprintln!(
        "Every library's frames {} its GPU upload",
        if upload::enabled() {
            "include"
        } else {
            "don't include (no GPU adapter)"
        }
    );
    let mut sprig = sprig_scenes::Sprig::new(gpu);

    let mut results: Vec<(Scene, Library, Stats)> = Vec::new();
    for &scene in SCENES {
        if only.as_deref().is_some_and(|o| o != scene.key()) {
            continue;
        }
        let frames = if smoke {
            Frames { warmup: 1, timed: 3 }
        } else {
            let f = scene.frames();
            Frames {
                warmup: f.warmup,
                timed: f.timed * repeat,
            }
        };
        for library in Library::ALL {
            if library_only.as_deref().is_some_and(|o| o != library.key()) {
                continue;
            }
            let stats = match library {
                Library::Sprig => sprig.run(scene, frames),
                Library::DearImGui => imgui_scenes::run(scene, frames),
                Library::Egui => egui_scenes::run(scene, frames),
            };
            eprintln!("{} / {}: done", scene.title(), library.title());
            results.push((scene, library, stats));
        }
    }
    // The device goes before the thread's other storage, as Sprig's does.
    upload::init(None);

    if smoke {
        // Allocations and bytes depend on the code, not the machine, so they're worth a look here.
        println!("| Scene | Library | Allocations | Bytes |\n|---|---|--:|--:|");
        for (scene, library, s) in &results {
            println!(
                "| {} | {} | {:.0} | {:.0} |",
                scene.title(),
                library.title(),
                s.allocations,
                s.bytes
            );
        }
        return;
    }
    print!("{}", table(&results));
    // A start is held to a budget, not raced.
    for (_, library, s) in results.iter().filter(|(scene, ..)| *scene == Scene::Startup) {
        let verdict = if s.median_us <= STARTUP_BUDGET_US {
            "within"
        } else {
            "OVER"
        };
        println!();
        println!(
            "Startup, {}: {:.1} ms, {verdict} the {:.0} ms budget",
            library.title(),
            s.median_us / 1000.0,
            STARTUP_BUDGET_US / 1000.0
        );
    }
    if let Some(path) = json {
        std::fs::write(&path, to_json(&results)).expect("the JSON file is written");
    }
}

/// Results as a markdown table: one row per scene and library.
fn table(results: &[(Scene, Library, Stats)]) -> String {
    let mut out =
        String::from("| Scene | Library | Median µs | p99 µs | Allocations | Bytes |\n|---|---|--:|--:|--:|--:|\n");
    for (scene, library, s) in results {
        let _ = writeln!(
            out,
            "| {} | {} | {:.1} | {:.1} | {:.0} | {:.0} |",
            scene.title(),
            library.title(),
            s.median_us,
            s.p99_us,
            s.allocations,
            s.bytes
        );
    }
    out
}

fn to_json(results: &[(Scene, Library, Stats)]) -> String {
    let rows: Vec<String> = results
        .iter()
        .map(|(scene, library, s)| {
            format!(
                "{{\"scene\":\"{}\",\"library\":\"{}\",\"median_us\":{:.3},\"p99_us\":{:.3},\"allocations\":{:.1},\"bytes\":{:.0}}}",
                scene.key(),
                library.key(),
                s.median_us,
                s.p99_us,
                s.allocations,
                s.bytes
            )
        })
        .collect();
    format!("[\n  {}\n]\n", rows.join(",\n  "))
}

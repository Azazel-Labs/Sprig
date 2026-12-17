//! The `sprig` command.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};

use sprig::{Document, Severity, Viewport};

mod canvases;
mod capture;
mod gpu_time;
mod playground;
mod record;
mod samples;

const USAGE: &str = "\
sprig: render, check and inspect Sprig pages

usage:
  sprig render <page.html | editor.rs | ...> [-o out.png] [--size WxH|Wxauto] [--scale N] [--time S] [--gpu] [--overdraw] [--system-fonts] [--browser]
  sprig view   <page.html | im.rs | widgets.rs | both.rs | editor.rs | gallery.rs | table.rs | hud.rs> [--size WxH] [--system-fonts] [--on-screen-keyboard]
               [--one-thread] [--event-driven] [--renderer auto|gpu|software] [--fps] [--no-vsync]
  sprig record <page.html | im.rs | ...> [-o clip.webp | -o frames/] [--size WxH] [--scale N] [--fps N] [--seconds S]
               [--script steps.txt] [--do \"move #play; click\"] [--quality N] [--no-cursor] [--gpu]
               [--encoder auto|ffmpeg|builtin] [--system-fonts] [--on-screen-keyboard]
  sprig capture <page.html | hud.rs | ... | frame.sprigcap> [-o frame.sprigcap] [--frames N] [--size WxH] [--scale N]
               [--time S] [--top N] [--draw N] [--pixel X Y] [--png out.png] [--heat out.png] [--gpu-time]
  sprig check  <page.html> [--json] [--size WxH|Wxauto] [--system-fonts] [--browser]
  sprig dump   <page.html> [--json] [--size WxH|Wxauto] [--system-fonts] [--browser]
  sprig playground [--port N] [--no-open] [--export DIR]
  sprig spec
  sprig --version

render   draws the page with the CPU reference renderer and writes a PNG (default: next to the page); a
         sample built from Rust runs a few frames first
view     opens the page in a window, drawn on the GPU, and reloads it when its files change; im.rs,
         widgets.rs, both.rs, editor.rs, gallery.rs, table.rs and hud.rs run the samples built from Rust, as an
         app would run them
record   plays the page over time, doing what a script says (glide the pointer to an element or a point,
         click, drag, type, press keys, scroll), and writes an animated WebP of it with the pointer drawn, or
         numbered PNGs when -o names a folder. A script is a step a line, or steps separated by `;` in --do:
           wait S | move AT [S] | click [AT [S]] | down | up | drag AT [S]
           type \"text\" [S a character] | key [Ctrl+|Shift+|Alt+|Meta+]Name | scroll DY [S] | leave
           resize W H [S] (the page narrows or widens at the clip's top left; --size is the clip)
         key Ctrl+Shift+W opens the widget inspector over the page, as in view, and steps aim into it first
         where AT is #id, X Y, or \"text\" an element shows (\"text\":2 for the second one drawn)
capture  runs the page (a sample with its app) for --frames updates (default 30), captures the next frame and
         prints what it cost and why: the update's stage times, its paint path and the named reason for any
         fallback, what was restyled and why, the GPU work estimated, the findings (what to change, costliest
         first), and the costliest draws. -o saves the capture to open later in place of a page. --draw N
         describes draw N (and --png replays the frame up to it, outlined); --pixel X Y lists every draw that
         shaded that device pixel, bottom to top; --heat writes the overdraw heat map; --gpu-time times the
         frame on this machine's GPU against a fixed reference drawn with it, each render pass apart, and
         again without each kind of draw (effects, canvases and backdrops too) and each top finding's draws
         (within noise says so). A sample's
         canvases (an app's own drawing) are left empty
check    reports every problem in the markup and styles; exits 1 if any is an error
dump     prints the laid-out boxes and text with their positions
playground  serves a page on this machine to edit markup in and see Sprig draw it as you type
spec     prints the supported HTML and CSS subset as JSON

--size   viewport in CSS pixels; `auto` height grows the page to fit (default 800xauto)
--scale  device pixels per CSS pixel (default 1)
--time   seconds into the page's animations to draw (default 0)
--gpu    render and record with the GPU renderer instead (the same pixels, to within rounding)
--overdraw  render a heat map of how many times the GPU renderer shades each pixel instead (black none, blue
         1 to 2, cyan 4, green 6, yellow 8, orange 12, red 16, magenta 24, white 32 or more), and print what
         the frame asks of the GPU: render passes, draws, instances and fragments by kind, and the overdraw
--system-fonts  find font families among the fonts installed here, as a browser does, and draw characters
         the chosen font lacks from the platform's fallback fonts; without it every machine draws the
         page the same way, with the built-in Inter
--browser  (experimental) read a page written for browsers, or an http(s) address, as sprig_components::browser::Browser does:
         with what it links to, its scripts not run, and the page scrolling in the viewport
--on-screen-keyboard  type into text fields on Sprig's own on-screen keyboard, opened by Enter or a click
         on a field, instead of this machine's keyboard
--one-thread  run the page and draw it on the window's thread, rather than each on a thread of its own
--event-driven  sleep when idle; wake for input, repaint, live reload and document animations
--renderer  native window backend: auto (the GPU, else the CPU, also when the only GPU is the CPU standing
         in for one), gpu (any GPU adapter, a CPU stand-in included), or software (no GPU initialization)
--fps    view shows frames a second and frame times in the window's title; record takes a number, its
         frames a second (default 30)
--no-vsync  present GPU frames uncapped (--vsync is the default); software follows the platform compositor
--seconds  how long record's clip runs (default: the script, and a moment after)
--script, --do  record's steps, from a file or the command line (both: the file's first)
--quality  record lossy at this quality, 1 to 100; without it every pixel is kept exactly. ffmpeg's lossy
         animated WebP can leave blocks of earlier frames where fine detail changes (blur, glow); for those,
         record to a folder and encode with libwebp itself (scripts/webp-anim.py)
--no-cursor  record without drawing the pointer
--encoder  what writes record's WebP: ffmpeg (its libwebp, a clip a fraction of the size), builtin (Sprig's
         own, no other program needed), or auto, ffmpeg when it's on the path (default)
--port   the playground's port on 127.0.0.1; 0 picks a free one (default 8642)
--no-open  don't open the playground in a browser
--export   write the playground as a static site to DIR instead, drawing in the browser with sprig-web
";

struct Args {
    command: String,
    page: Option<PathBuf>,
    out: Option<PathBuf>,
    viewport: Viewport,
    scale: f32,
    json: bool,
    gpu: bool,
    overdraw: bool,
    browser: bool,
    size_given: bool,
    time: f64,
    port: u16,
    open: bool,
    export: Option<PathBuf>,
    system_fonts: bool,
    on_screen_keyboard: bool,
    one_thread: bool,
    event_driven: bool,
    renderer: sprig::window::Renderer,
    fps: bool,
    vsync: bool,
    record_fps: u32,
    seconds: Option<f64>,
    script: String,
    steps: String,
    quality: record::webp::Quality,
    cursor: bool,
    encoder: record::Encoder,
    capture: capture::CaptureArgs,
}

fn parse_size(s: &str) -> Option<Viewport> {
    let (w, h) = s.split_once(['x', 'X'])?;
    let width: f32 = w.parse().ok().filter(|v: &f32| *v > 0.0)?;
    if h == "auto" {
        return Some(Viewport {
            width,
            height: width * 0.75,
            auto_height: true,
        });
    }
    let height: f32 = h.parse().ok().filter(|v: &f32| *v > 0.0)?;
    Some(Viewport {
        width,
        height,
        auto_height: false,
    })
}

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let command = it.next().ok_or_else(|| USAGE.to_string())?;
    let mut args = Args {
        command,
        page: None,
        out: None,
        viewport: parse_size("800xauto").expect("default size"),
        scale: 1.0,
        json: false,
        gpu: false,
        overdraw: false,
        browser: false,
        size_given: false,
        time: 0.0,
        port: 8642,
        open: true,
        export: None,
        system_fonts: false,
        on_screen_keyboard: false,
        one_thread: false,
        event_driven: false,
        renderer: sprig::window::Renderer::Auto,
        fps: false,
        vsync: true,
        record_fps: 30,
        seconds: None,
        script: String::new(),
        steps: String::new(),
        quality: record::webp::Quality::Lossless,
        encoder: record::Encoder::Auto,
        cursor: true,
        capture: capture::CaptureArgs {
            frames: 30,
            top: 10,
            ..Default::default()
        },
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => args.out = Some(it.next().ok_or("-o needs a file")?.into()),
            "--size" => {
                let v = it.next().ok_or("--size needs WxH or Wxauto")?;
                args.viewport = parse_size(&v).ok_or_else(|| format!("bad --size `{v}`: expected WxH or Wxauto"))?;
                args.size_given = true;
            }
            "--scale" => {
                let v = it.next().ok_or("--scale needs a number")?;
                args.scale = v
                    .parse()
                    .ok()
                    .filter(|s: &f32| *s > 0.0 && *s <= 8.0)
                    .ok_or_else(|| format!("bad --scale `{v}`: expected a number from 0 to 8"))?;
            }
            "--time" => {
                let v = it.next().ok_or("--time needs a number of seconds")?;
                args.time = v
                    .parse()
                    .ok()
                    .filter(|t: &f64| t.is_finite() && *t >= 0.0)
                    .ok_or_else(|| format!("bad --time `{v}`: expected seconds, 0 or more"))?;
            }
            "--port" => {
                let v = it.next().ok_or("--port needs a number")?;
                args.port = v
                    .parse()
                    .map_err(|_| format!("bad --port `{v}`: expected a number from 0 to 65535"))?;
            }
            "--fps" if args.command == "record" => {
                let v = it.next().ok_or("--fps needs a number")?;
                args.record_fps = v
                    .parse()
                    .ok()
                    .filter(|f: &u32| (1..=120).contains(f))
                    .ok_or_else(|| format!("bad --fps `{v}`: expected 1 to 120"))?;
            }
            "--seconds" => {
                let v = it.next().ok_or("--seconds needs a number")?;
                args.seconds = Some(
                    v.parse()
                        .ok()
                        .filter(|t: &f64| t.is_finite() && *t > 0.0 && *t <= 600.0)
                        .ok_or_else(|| format!("bad --seconds `{v}`: expected more than 0, up to 600"))?,
                );
            }
            "--script" => {
                let path = it.next().ok_or("--script needs a file")?;
                args.script = std::fs::read_to_string(&path).map_err(|e| format!("can't read {path}: {e}"))?;
            }
            "--do" => args.steps = it.next().ok_or("--do needs steps")?,
            "--quality" => {
                let v = it.next().ok_or("--quality needs a number")?;
                let q = v
                    .parse()
                    .ok()
                    .filter(|q: &u8| (1..=100).contains(q))
                    .ok_or_else(|| format!("bad --quality `{v}`: expected 1 to 100"))?;
                args.quality = record::webp::Quality::Lossy(q);
            }
            "--no-cursor" => args.cursor = false,
            "--frames" => {
                let v = it.next().ok_or("--frames needs a number")?;
                args.capture.frames = v
                    .parse()
                    .ok()
                    .filter(|n: &u32| (1..=10_000).contains(n))
                    .ok_or_else(|| format!("bad --frames `{v}`: expected 1 to 10000"))?;
            }
            "--top" => {
                let v = it.next().ok_or("--top needs a number")?;
                args.capture.top = v.parse().map_err(|_| format!("bad --top `{v}`: expected a number"))?;
            }
            "--draw" => {
                let v = it.next().ok_or("--draw needs a draw's number")?;
                args.capture.draw = Some(v.parse().map_err(|_| format!("bad --draw `{v}`: expected a number"))?);
            }
            "--pixel" => {
                let (x, y) = (it.next(), it.next());
                let parse = |v: Option<String>| v.and_then(|v| v.parse::<u32>().ok());
                args.capture.pixel = Some((
                    parse(x).ok_or("--pixel needs X Y")?,
                    parse(y).ok_or("--pixel needs X Y")?,
                ));
            }
            "--png" => args.capture.png = Some(it.next().ok_or("--png needs a file")?.into()),
            "--heat" => args.capture.heat = Some(it.next().ok_or("--heat needs a file")?.into()),
            "--gpu-time" => args.capture.gpu_time = true,
            "--encoder" => {
                args.encoder = match it.next().as_deref() {
                    Some("auto") => record::Encoder::Auto,
                    Some("ffmpeg") => record::Encoder::Ffmpeg,
                    Some("builtin") => record::Encoder::Builtin,
                    _ => return Err("--encoder needs auto, ffmpeg or builtin".into()),
                }
            }
            "--no-open" => args.open = false,
            "--export" => args.export = Some(it.next().ok_or("--export needs a directory")?.into()),
            "--json" => args.json = true,
            "--gpu" => args.gpu = true,
            "--overdraw" => args.overdraw = true,
            "--browser" => args.browser = true,
            "--system-fonts" => args.system_fonts = true,
            "--on-screen-keyboard" => args.on_screen_keyboard = true,
            "--one-thread" => args.one_thread = true,
            "--event-driven" => args.event_driven = true,
            "--renderer" => {
                args.renderer = match it.next().as_deref() {
                    Some("auto") => sprig::window::Renderer::Auto,
                    Some("gpu") => sprig::window::Renderer::Gpu,
                    Some("software") => sprig::window::Renderer::Software,
                    _ => return Err("--renderer needs auto, gpu or software".into()),
                };
            }
            "--fps" => args.fps = true,
            "--vsync" => args.vsync = true,
            "--no-vsync" => args.vsync = false,
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`\n\n{USAGE}")),
            _ if args.page.is_none() => args.page = Some(a.into()),
            _ => return Err(format!("unexpected argument `{a}`\n\n{USAGE}")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("sprig: {e}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Args) -> Result<ExitCode, String> {
    match args.command.as_str() {
        "spec" => {
            println!("{}", sprig::spec_json());
            Ok(ExitCode::SUCCESS)
        }
        "--version" | "-V" | "version" => {
            println!("sprig {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        "playground" => {
            if let Some(page) = &args.page {
                return Err(format!(
                    "playground takes no page (got `{}`)\n\n{USAGE}",
                    page.display()
                ));
            }
            match &args.export {
                Some(dir) => playground::export(dir)?,
                None => playground::serve(args.port, args.open)?,
            }
            Ok(ExitCode::SUCCESS)
        }
        "view" => {
            let page = args.page.clone().ok_or_else(|| {
                format!(
                    "view needs a page

{USAGE}"
                )
            })?;
            let mut options = sprig::window::Options::default();
            if args.size_given {
                options.size = (args.viewport.width, args.viewport.height);
            }
            options.system_fonts = args.system_fonts;
            options.on_screen_keyboard = args.on_screen_keyboard;
            options.threads = !args.one_thread;
            options.event_driven = args.event_driven;
            options.renderer = args.renderer;
            options.effects = samples::effects();
            options.show_fps = args.fps;
            options.vsync = args.vsync;
            let name = page.to_string_lossy().into_owned();
            // A sample built from Rust, unless there's a file by that name.
            let built = samples::SAMPLES.iter().any(|(n, html)| *n == name && html.is_empty());
            if built && !page.exists() {
                let doc = samples::document(&name, "");
                // The app's canvases, once the page's thread has made it.
                let canvases = Arc::new(OnceLock::new());
                options.canvases = Some(sprig::window::SharedCanvases::new(canvases::Window(canvases.clone())));
                let make = move |doc: &mut Document| -> sprig::window::FrameFn {
                    doc.set_event_log(true);
                    let mut app = samples::app(&name, doc).expect("a sample built from Rust");
                    if let Some(drawn) = app.canvases(doc) {
                        _ = canvases.set(drawn);
                    }
                    Box::new(move |doc, time| app.frame(doc, time))
                };
                sprig::window::run_app(page.to_string_lossy().as_ref(), doc, options, Box::new(make))?;
            } else {
                sprig::window::run(&page, options)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        "record" => {
            let page = args
                .page
                .clone()
                .ok_or_else(|| format!("record needs a page\n\n{USAGE}"))?;
            let viewport = if args.size_given {
                args.viewport
            } else {
                parse_size("960x600").expect("record's size")
            };
            record::run(&record::Options {
                page,
                out: args.out.clone(),
                viewport,
                scale: args.scale,
                fps: args.record_fps,
                seconds: args.seconds,
                script: format!("{}\n{}", args.script, args.steps),
                quality: args.quality,
                cursor: args.cursor,
                system_fonts: args.system_fonts,
                on_screen_keyboard: args.on_screen_keyboard,
                gpu: args.gpu,
                encoder: args.encoder,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        "capture" => {
            capture::run(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        "render" | "check" | "dump" => {
            let page = args
                .page
                .clone()
                .ok_or_else(|| format!("{} needs a page\n\n{USAGE}", args.command))?;
            let name = page.to_string_lossy().into_owned();
            let built = samples::SAMPLES.iter().any(|(n, html)| *n == name && html.is_empty()) && !page.exists();
            let mut browser = None;
            let mut own = if args.browser {
                use sprig::components::browser::{Browser, url};
                let address = if url::scheme(&name).is_some_and(|s| s == "http" || s == "https") {
                    name.clone()
                } else {
                    let full = std::path::absolute(&page).map_err(|e| format!("can't find {}: {e}", page.display()))?;
                    url::file_url(&full)
                };
                let mut b = Browser::web();
                b.navigate(&address).map_err(|e| format!("can't read {name}: {e}"))?;
                browser = Some(b);
                None
            } else if built {
                Some(samples::document(&name, ""))
            } else {
                Some(Document::open(&page).map_err(|e| format!("can't read {}: {e}", page.display()))?)
            };
            let doc = match (&mut own, &mut browser) {
                (Some(doc), _) => doc,
                (None, Some(b)) => b.document_mut(),
                (None, None) => unreachable!("a page or a browser"),
            };
            doc.set_system_fonts(args.system_fonts);
            doc.set_effects(samples::effects());
            // A sample built from Rust runs a few frames first, as in a window: what it lays out one frame (a
            // popup's place, a log's lines in view) it reads back the next.
            let mut canvases = None;
            if let Some(mut app) = built.then(|| samples::app(&name, doc)).flatten() {
                canvases = app.canvases(doc);
                for _ in 0..4 {
                    app.frame(doc, args.time);
                    doc.update(args.viewport);
                }
            }
            // Loaded at 0 s, when its animations start, and drawn `--time` seconds on.
            if args.time > 0.0 {
                doc.update(args.viewport);
                doc.set_time(args.time);
            }
            let frame = doc.frame(args.viewport);
            let mut diagnostics = doc.diagnostics();
            diagnostics.extend(frame.diagnostics.iter().cloned());
            let errors = diagnostics.iter().filter(|d| d.severity == Severity::Error).count();
            match args.command.as_str() {
                "check" => {
                    if args.json {
                        println!("{}", doc.render_diagnostics_json(&diagnostics));
                    } else {
                        print!("{}", doc.render_diagnostics(&diagnostics));
                        let warnings = diagnostics.len() - errors;
                        println!(
                            "{}: {errors} error{}, {warnings} warning{}",
                            page.display(),
                            s(errors),
                            s(warnings)
                        );
                    }
                    Ok(if errors > 0 {
                        ExitCode::FAILURE
                    } else {
                        ExitCode::SUCCESS
                    })
                }
                "dump" => {
                    if args.json {
                        println!("{}", doc.dump_json(&frame));
                    } else {
                        print!("{}", doc.dump(&frame));
                    }
                    Ok(ExitCode::SUCCESS)
                }
                _ => {
                    eprint!("{}", doc.render_diagnostics(&diagnostics));
                    let mut image = if args.gpu || args.overdraw {
                        let (device, queue) = sprig::gpu::headless_device().ok_or("no GPU adapter for --gpu")?;
                        let mut renderer =
                            sprig::gpu::Renderer::new(&device, sprig::gpu::wgpu::TextureFormat::Rgba8Unorm);
                        let list = frame.display_list.scaled(args.scale);
                        let canvases = canvases.as_deref();
                        let mut image = canvases::gpu_image(
                            &mut renderer,
                            (&device, &queue),
                            &list,
                            doc.engine_mut(),
                            canvases,
                            args.scale,
                        );
                        if args.overdraw {
                            eprint!("{}", renderer.core().frame_stats());
                            let map = renderer.core().overdraw();
                            eprintln!("most shaded pixel: {} times", map.max());
                            (image.width, image.height) = map.size;
                            image.pixels = map.heat_map();
                        }
                        image
                    } else if let Some(canvases) = canvases.as_deref() {
                        let list = frame.display_list.scaled(args.scale);
                        canvases::cpu_image(&list, doc.engine_mut(), Some(canvases), args.scale)
                    } else {
                        doc.render(&frame, args.scale)
                    };
                    // On white, as a browser shows a page.
                    image.over(sprig::style::values::Color::WHITE);
                    let out = args.out.clone().unwrap_or_else(|| page.with_extension("png"));
                    write_png(&out, image.width, image.height, &image.pixels)?;
                    eprintln!("wrote {} ({}x{})", out.display(), image.width, image.height);
                    Ok(ExitCode::SUCCESS)
                }
            }
        }
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    }
}

fn s(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

pub(crate) fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("can't create {}: {e}", path.display()))?;
    encode_png(
        std::io::BufWriter::new(file),
        width,
        height,
        rgba,
        png::Compression::Balanced,
    )
    .map_err(|e| format!("can't write {}: {e}", path.display()))
}

/// Encodes an RGBA8 image as a PNG into `out`.
fn encode_png(
    out: impl std::io::Write,
    width: u32,
    height: u32,
    rgba: &[u8],
    compression: png::Compression,
) -> Result<(), String> {
    let mut enc = png::Encoder::new(out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(compression);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(rgba).map_err(|e| e.to_string())?;
    w.finish().map_err(|e| e.to_string())
}

//! The `sprig` command.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sprig::{Document, Severity, Viewport};

mod playground;
mod samples;

const USAGE: &str = "\
sprig: render, check and inspect Sprig pages

usage:
  sprig render <page.html | editor.rs | ...> [-o out.png] [--size WxH|Wxauto] [--scale N] [--time S] [--gpu] [--system-fonts]
  sprig view   <page.html | im.rs | widgets.rs | both.rs | editor.rs | gallery.rs> [--size WxH] [--system-fonts] [--on-screen-keyboard]
               [--one-thread] [--fps] [--no-vsync]
  sprig check  <page.html> [--json] [--size WxH|Wxauto] [--system-fonts]
  sprig dump   <page.html> [--json] [--size WxH|Wxauto] [--system-fonts]
  sprig playground [--port N] [--no-open] [--export DIR]
  sprig spec
  sprig --version

render   draws the page with the CPU reference renderer and writes a PNG (default: next to the page); a
         sample built from Rust runs a few frames first
view     opens the page in a window, drawn on the GPU, and reloads it when its files change; im.rs,
         widgets.rs, both.rs, editor.rs and gallery.rs run the samples built from Rust, as an app would run them
check    reports every problem in the markup and styles; exits 1 if any is an error
dump     prints the laid-out boxes and text with their positions
playground  serves a page on this machine to edit markup in and see Sprig draw it as you type
spec     prints the supported HTML and CSS subset as JSON

--size   viewport in CSS pixels; `auto` height grows the page to fit (default 800xauto)
--scale  device pixels per CSS pixel (default 1)
--time   seconds into the page's animations to draw (default 0)
--gpu    render with the GPU renderer instead (the same pixels, to within rounding)
--system-fonts  find font families among the fonts installed here, as a browser does, and draw characters
         the chosen font lacks from the platform's fallback fonts; without it every machine draws the
         page the same way, with the built-in Inter
--on-screen-keyboard  type into text fields on Sprig's own on-screen keyboard, opened by Enter or a click
         on a field, instead of this machine's keyboard
--one-thread  run the page and draw it on the window's thread, rather than each on a thread of its own
--fps    show frames a second and frame times in the window's title
--no-vsync  draw frames as fast as they go rather than at the display's refresh (--vsync, the default)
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
    size_given: bool,
    time: f64,
    port: u16,
    open: bool,
    export: Option<PathBuf>,
    system_fonts: bool,
    on_screen_keyboard: bool,
    one_thread: bool,
    fps: bool,
    vsync: bool,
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
        size_given: false,
        time: 0.0,
        port: 8642,
        open: true,
        export: None,
        system_fonts: false,
        on_screen_keyboard: false,
        one_thread: false,
        fps: false,
        vsync: true,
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
            "--no-open" => args.open = false,
            "--export" => args.export = Some(it.next().ok_or("--export needs a directory")?.into()),
            "--json" => args.json = true,
            "--gpu" => args.gpu = true,
            "--system-fonts" => args.system_fonts = true,
            "--on-screen-keyboard" => args.on_screen_keyboard = true,
            "--one-thread" => args.one_thread = true,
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
            options.effects = samples::effects();
            options.show_fps = args.fps;
            options.vsync = args.vsync;
            let name = page.to_string_lossy().into_owned();
            // A sample built from Rust, unless there's a file by that name.
            let built = samples::SAMPLES.iter().any(|(n, html)| *n == name && html.is_empty());
            if built && !page.exists() {
                let doc = samples::document(&name, "");
                let make = move |doc: &mut Document| -> sprig::window::FrameFn {
                    doc.set_event_log(true);
                    let mut app = samples::app(&name, doc).expect("a sample built from Rust");
                    Box::new(move |doc, time| app.frame(doc, time))
                };
                sprig::window::run_app(page.to_string_lossy().as_ref(), doc, options, Box::new(make))?;
            } else {
                sprig::window::run(&page, options)?;
            }
            Ok(ExitCode::SUCCESS)
        }
        "render" | "check" | "dump" => {
            let page = args
                .page
                .clone()
                .ok_or_else(|| format!("{} needs a page\n\n{USAGE}", args.command))?;
            let name = page.to_string_lossy().into_owned();
            let built = samples::SAMPLES.iter().any(|(n, html)| *n == name && html.is_empty()) && !page.exists();
            let mut doc = if built {
                samples::document(&name, "")
            } else {
                Document::open(&page).map_err(|e| format!("can't read {}: {e}", page.display()))?
            };
            doc.set_system_fonts(args.system_fonts);
            doc.set_effects(samples::effects());
            // A sample built from Rust runs a few frames first, as in a window: what it lays out one frame (a
            // popup's place, a log's lines in view) it reads back the next.
            if let Some(mut app) = built.then(|| samples::app(&name, &mut doc)).flatten() {
                for _ in 0..4 {
                    app.frame(&mut doc, args.time);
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
                    let mut image = if args.gpu {
                        let (device, queue) = sprig::gpu::headless_device().ok_or("no GPU adapter for --gpu")?;
                        let mut renderer =
                            sprig::gpu::Renderer::new(&device, sprig::gpu::wgpu::TextureFormat::Rgba8Unorm);
                        let list = frame.display_list.scaled(args.scale);
                        renderer.render_image(&device, &queue, &list, doc.engine_mut())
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

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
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

//! The `sprig` command.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sprig_ui::{Document, Severity, Viewport};

const USAGE: &str = "\
sprig: render, check and inspect Sprig pages

usage:
  sprig render <page.html> [-o out.png] [--size WxH|Wxauto] [--scale N]
  sprig check  <page.html> [--json] [--size WxH|Wxauto]
  sprig dump   <page.html> [--json] [--size WxH|Wxauto]
  sprig spec
  sprig --version

render   draws the page with the CPU reference renderer and writes a PNG (default: next to the page)
check    reports every problem in the markup and styles; exits 1 if any is an error
dump     prints the laid-out boxes and text with their positions
spec     prints the supported HTML and CSS subset as JSON

--size   viewport in CSS pixels; `auto` height grows the page to fit (default 800xauto)
--scale  device pixels per CSS pixel (default 1)
";

struct Args {
    command: String,
    page: Option<PathBuf>,
    out: Option<PathBuf>,
    viewport: Viewport,
    scale: f32,
    json: bool,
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
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" | "--out" => args.out = Some(it.next().ok_or("-o needs a file")?.into()),
            "--size" => {
                let v = it.next().ok_or("--size needs WxH or Wxauto")?;
                args.viewport = parse_size(&v).ok_or_else(|| format!("bad --size `{v}`: expected WxH or Wxauto"))?;
            }
            "--scale" => {
                let v = it.next().ok_or("--scale needs a number")?;
                args.scale = v
                    .parse()
                    .ok()
                    .filter(|s: &f32| *s > 0.0 && *s <= 8.0)
                    .ok_or_else(|| format!("bad --scale `{v}`: expected a number from 0 to 8"))?;
            }
            "--json" => args.json = true,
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
            println!("{}", sprig_ui::spec_json());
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
        "render" | "check" | "dump" => {
            let page = args
                .page
                .clone()
                .ok_or_else(|| format!("{} needs a page\n\n{USAGE}", args.command))?;
            let mut doc = Document::open(&page).map_err(|e| format!("can't read {}: {e}", page.display()))?;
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
                    let image = doc.render(&frame, args.scale);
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
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(rgba).map_err(|e| e.to_string())?;
    Ok(())
}

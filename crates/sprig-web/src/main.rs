//! The playground's renderer for the web, built as a WASI command (`wasm32-wasip1`) that the published
//! playground runs in a worker; it builds for any target, and runs the same way anywhere.
//!
//! Its arguments are the page's name, the viewport's width and height in CSS pixels, device pixels per CSS
//! pixel, and seconds into the page's animations. It reads the page's markup from stdin, draws it on the CPU,
//! and writes one line of JSON, as `sprig playground` answers a render with but without the PNG, then the
//! image as RGBA bytes, row by row. A page it can't draw ends it with a message on stderr and status 1.

use std::io::{Read, Write};
use std::time::Instant;

use sprig_ui::{Document, Viewport};

#[path = "../../sprig-cli/src/samples.rs"]
#[allow(dead_code)]
mod samples;

/// The largest image side drawn, in device pixels; taller pages are cut off there, and said to be.
const MAX_SIDE: u32 = 8192;

fn main() {
    if let Err(e) = run() {
        eprintln!("sprig-web: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, width, height, scale, time] = args.as_slice() else {
        return Err(format!(
            "expected the page's name, width, height, scale and time; got {} arguments",
            args.len()
        ));
    };
    let number = |key: &str, value: &str, min: f64, max: f64| {
        value
            .parse::<f64>()
            .ok()
            .filter(|v| (min..=max).contains(v))
            .ok_or_else(|| format!("bad {key} `{value}`: expected a number from {min} to {max}"))
    };
    let params = Params {
        name: name.clone(),
        width: number("width", width, 1.0, 4096.0)? as f32,
        height: number("height", height, 1.0, 4096.0)? as f32,
        scale: number("scale", scale, 0.25, 4.0)? as f32,
        time: number("time", time, 0.0, 86400.0)?,
    };
    let mut html = String::new();
    std::io::stdin()
        .read_to_string(&mut html)
        .map_err(|e| format!("can't read the page: {e}"))?;
    let (json, image) = render(&html, &params);
    let mut out = std::io::stdout().lock();
    out.write_all(json.as_bytes())
        .and_then(|()| out.write_all(b"\n"))
        .and_then(|()| out.write_all(&image.pixels))
        .and_then(|()| out.flush())
        .map_err(|e| format!("can't write the image: {e}"))
}

struct Params {
    name: String,
    width: f32,
    height: f32,
    scale: f32,
    time: f64,
}

/// Draws `html` as `params` asks: the JSON describing it, and the image.
fn render(html: &str, params: &Params) -> (String, sprig_ui::Image) {
    let start = Instant::now();
    let mut doc = Document::from_html(&params.name, html);
    doc.load_links_with(|href| samples::file(href).map(|css| (href.to_string(), css.to_string())));
    doc.load_animations_with(|src| samples::file(src).map(str::to_string));
    doc.set_time(params.time);
    let mut frame = doc.frame(Viewport {
        width: params.width,
        height: params.height,
        auto_height: true,
    });
    let mut diagnostics = doc.diagnostics();
    diagnostics.extend(frame.diagnostics.iter().cloned());
    let layout_ms = ms(start);

    let mut notes = Vec::new();
    let max_side = MAX_SIDE as f32;
    let mut scale = params.scale;
    if params.width * scale > max_side {
        scale = max_side / params.width;
        notes.push(format!(
            "drawn at {scale:.2} device pixels per CSS pixel, not {}: the image can be at most {max_side} pixels wide",
            params.scale
        ));
    }
    frame.display_list = frame.display_list.scaled(scale);
    let size = &mut frame.display_list.size;
    // A short page still fills the pane with its canvas color, as a browser window does.
    size.1 = size.1.max(params.height * scale);
    if size.1 > max_side {
        notes.push(format!(
            "the page is {:.0} CSS pixels tall: only the top {:.0} are drawn",
            size.1 / scale,
            max_side / scale
        ));
        size.1 = max_side;
    }
    let start = Instant::now();
    // Already scaled.
    let image = doc.render(&frame, 1.0);
    let draw_ms = ms(start);
    let notes: Vec<String> = notes.iter().map(|n| samples::json_string(n)).collect();
    let json = format!(
        "{{\"width\":{},\"height\":{},\"scale\":{},\"renderer\":\"wasm\",\"layout_ms\":{:.3},\"draw_ms\":{:.3},\
         \"animating\":{},\"notes\":[{}],\"diagnostics\":{}}}",
        image.width,
        image.height,
        scale,
        layout_ms,
        draw_ms,
        doc.is_animating(),
        notes.join(","),
        // On one line, as the JSON ends at the first: the list puts each diagnostic on its own, and strings in it
        // never hold a raw newline.
        doc.render_diagnostics_json(&diagnostics).replace('\n', "")
    );
    (json, image)
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sample_draws_as_rgba() {
        for (name, html) in samples::SAMPLES {
            let params = Params {
                name: name.to_string(),
                width: 320.0,
                height: 200.0,
                scale: 1.0,
                time: 0.5,
            };
            let (json, image) = render(html, &params);
            assert!(json.starts_with("{\"width\":320,"), "{name}: {json}");
            assert!(!json.contains('\n'), "{name}");
            assert!(!json.contains("\"severity\":\"error\""), "{name}: {json}");
            assert_eq!(image.pixels.len(), (image.width * image.height * 4) as usize, "{name}");
        }
    }

    #[test]
    fn a_page_with_problems_still_answers_on_one_line() {
        let params = Params {
            name: "typo.html".into(),
            width: 200.0,
            height: 100.0,
            scale: 1.0,
            time: 0.0,
        };
        let (json, _) = render("<body style=\"justify-\n<p>one</p><p>two</p>", &params);
        assert!(!json.contains('\n'), "{json}");
        assert!(json.contains("\"severity\":\"error\""), "{json}");
    }
}

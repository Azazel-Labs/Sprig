//! `sprig playground`: a page on a local server to edit markup in and see Sprig draw it as you type.
//!
//! The server speaks just enough HTTP for the page: `GET /` serves it, with the samples built in, and
//! `POST /render` takes a page's markup and returns the PNG Sprig draws of it, with the diagnostics, as JSON.
//! It reads no files: the pages' linked style sheets and animations come from the examples built into it. It
//! also serves those, and the built-in font, for the page's side by side view of the markup in the browser.
//!
//! [`export`] writes the same page as a static site that draws in the browser instead, with `sprig-web` built
//! as WebAssembly: the playground published on GitHub Pages.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sprig::Viewport;

use crate::samples::{self, FILES, effects, file, json_string, samples_json};

const PAGE: &str = include_str!("playground.html");
/// The built-in font, for the browser's view of the markup, and its license.
const FONTS: &[(&str, &[u8])] = &[
    ("fonts/InterVariable.ttf", sprig::text::INTER),
    ("fonts/InterVariable-Italic.ttf", sprig::text::INTER_ITALIC),
    (
        "fonts/Inter-OFL.txt",
        include_bytes!("../../sprig-text/fonts/Inter-OFL.txt"),
    ),
];

/// The most markup a render request may carry.
const MAX_BODY: usize = 4 << 20;
/// The most a request's line and headers may take.
const MAX_HEAD: usize = 16 << 10;
/// The largest image side drawn, in device pixels; taller pages are cut off there, and said to be.
const MAX_SIDE: u32 = 8192;

/// Starts the server on `port` (any free one for 0) and serves until the process is stopped.
pub fn serve(port: u16, open: bool) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("can't listen on 127.0.0.1:{port}: {e} (choose another port with --port)"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let url = format!("http://127.0.0.1:{port}/");
    let gpu = Gpu::new();
    eprintln!(
        "Sprig playground at {url} (drawing on the {}; Ctrl+C stops it)",
        if gpu.is_some() {
            "GPU"
        } else {
            "CPU: no GPU adapter was found"
        }
    );
    if open && let Err(e) = open_browser(&url) {
        eprintln!("can't open a browser ({e}): open {url} yourself");
    }
    let state = Arc::new(State {
        gpu: Mutex::new(gpu),
        page: page_html(),
        port,
    });
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let state = Arc::clone(&state);
                std::thread::spawn(move || {
                    if let Err(e) = handle(stream, &state) {
                        eprintln!("playground: {e}");
                    }
                });
            }
            Err(e) => eprintln!("playground: a connection failed: {e}"),
        }
    }
    Ok(())
}

struct State {
    /// The GPU to draw with, if there is one. Renders take turns on it.
    gpu: Mutex<Option<Gpu>>,
    page: String,
    port: u16,
}

struct Gpu {
    device: sprig::gpu::wgpu::Device,
    queue: sprig::gpu::wgpu::Queue,
    /// Kept from page to page, as `sprig view` keeps it across reloads: every page's fonts get the same ids.
    renderer: sprig::gpu::Renderer,
}

impl Gpu {
    fn new() -> Option<Gpu> {
        let (device, queue) = sprig::gpu::headless_device()?;
        let renderer = sprig::gpu::Renderer::new(&device, sprig::gpu::wgpu::TextureFormat::Rgba8Unorm);
        Some(Gpu {
            device,
            queue,
            renderer,
        })
    }

    fn max_side(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d.min(MAX_SIDE)
    }
}

fn open_browser(url: &str) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    let status = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("the opener exited with {status}")))
    }
}

/// The page, with the samples in it, talking to this server.
fn page_html() -> String {
    PAGE.replace("/*SAMPLES*/[]", &samples_json())
        .replace("/*SPEC*/null", &sprig::spec_json())
}

/// Writes the playground to `dir` as a static site that draws pages in the browser: `index.html`, the font, and
/// the files pages link to. It needs `sprig_web.js` and `sprig_web_bg.wasm` beside them: `sprig-web` built for
/// `wasm32-unknown-unknown`, then wrapped by `wasm-bindgen --target web`.
pub fn export(dir: &std::path::Path) -> Result<(), String> {
    let page = page_html();
    let backend = "/*BACKEND*/\"server\"";
    if !page.contains(backend) {
        return Err("the playground page has no backend to set (a bug)".into());
    }
    let mut files: Vec<(&str, Vec<u8>)> = vec![("index.html", page.replace(backend, "\"wasm\"").into_bytes())];
    files.extend(FONTS.iter().map(|(name, bytes)| (*name, bytes.to_vec())));
    files.extend(FILES.iter().map(|(name, text)| (*name, text.as_bytes().to_vec())));
    for (name, bytes) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("can't make {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("can't write {}: {e}", path.display()))?;
    }
    eprintln!(
        "wrote the playground to {}: put sprig_web.js and sprig_web_bg.wasm beside its index.html",
        dir.display()
    );
    Ok(())
}

fn handle(stream: TcpStream, state: &State) -> Result<(), String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let reply = match read_request(&mut reader) {
        Ok(request) => respond(&request, state),
        Err(e) => Reply::text(e.status, &e.message),
    };
    let mut stream = reader.into_inner();
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        reason(reply.status),
        reply.content_type,
        reply.body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&reply.body))
        .and_then(|()| stream.flush())
        .map_err(|e| format!("can't send the reply: {e}"))
}

fn respond(request: &Request, state: &State) -> Reply {
    // A page elsewhere that names this server by another host (DNS rebinding) is turned away.
    let host_ok = request.host.as_deref().is_some_and(|h| {
        let (name, port) = h.rsplit_once(':').unwrap_or((h, ""));
        matches!(name, "127.0.0.1" | "localhost") && (port.is_empty() || port == state.port.to_string())
    });
    if !host_ok {
        return Reply::text(403, "the playground only answers to 127.0.0.1 or localhost");
    }
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => Reply {
            status: 200,
            content_type: "text/html; charset=utf-8",
            body: state.page.clone().into_bytes(),
        },
        ("GET", "/favicon.ico") => Reply {
            status: 204,
            content_type: "text/plain",
            body: Vec::new(),
        },
        ("POST", "/render") => {
            let params = match Params::parse(&request.query) {
                Ok(p) => p,
                Err(e) => return Reply::text(400, &e),
            };
            let Ok(html) = std::str::from_utf8(&request.body) else {
                return Reply::text(400, "the page isn't UTF-8");
            };
            let mut gpu = state.gpu.lock().unwrap_or_else(PoisonError::into_inner);
            let rendered =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(html, &params, gpu.as_mut())));
            match rendered {
                Ok(Ok(r)) => Reply {
                    status: 200,
                    content_type: "application/json",
                    body: r.json().into_bytes(),
                },
                Ok(Err(e)) => Reply::text(500, &e),
                Err(_) => {
                    // A crash may have left the device in any state: make a new one for the next render.
                    *gpu = Gpu::new();
                    Reply::text(
                        500,
                        "Sprig crashed drawing this page (a bug: the message is in the terminal)",
                    )
                }
            }
        }
        ("GET", path) => asset(&path[1..]).unwrap_or_else(|| Reply::text(404, "not found")),
        ("POST", _) => Reply::text(404, "not found"),
        _ => Reply::text(405, "only GET and POST"),
    }
}

/// A font or a file pages link to, by its path.
fn asset(path: &str) -> Option<Reply> {
    if let Some((_, bytes)) = FONTS.iter().find(|(name, _)| *name == path) {
        let content_type = if path.ends_with(".ttf") {
            "font/ttf"
        } else {
            "text/plain; charset=utf-8"
        };
        return Some(Reply {
            status: 200,
            content_type,
            body: bytes.to_vec(),
        });
    }
    let (name, text) = FILES.iter().find(|(name, _)| *name == path)?;
    Some(Reply {
        status: 200,
        content_type: if name.ends_with(".css") {
            "text/css; charset=utf-8"
        } else {
            "application/json"
        },
        body: text.as_bytes().to_vec(),
    })
}

struct Reply {
    status: u16,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn text(status: u16, message: &str) -> Reply {
        Reply {
            status,
            content_type: "text/plain; charset=utf-8",
            body: message.as_bytes().to_vec(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "200 OK",
        204 => "204 No Content",
        400 => "400 Bad Request",
        403 => "403 Forbidden",
        404 => "404 Not Found",
        405 => "405 Method Not Allowed",
        413 => "413 Content Too Large",
        431 => "431 Request Header Fields Too Large",
        _ => "500 Internal Server Error",
    }
}

#[derive(Debug, PartialEq)]
struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    host: Option<String>,
    body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
struct HttpError {
    status: u16,
    message: String,
}

fn bad(status: u16, message: impl Into<String>) -> HttpError {
    HttpError {
        status,
        message: message.into(),
    }
}

/// Reads one request: its line, the headers it needs, and a body of `Content-Length` bytes.
fn read_request(reader: &mut impl BufRead) -> Result<Request, HttpError> {
    let mut head = 0;
    let mut line = String::new();
    let mut next_line = |line: &mut String| -> Result<(), HttpError> {
        line.clear();
        let n = reader
            .by_ref()
            .take((MAX_HEAD - head) as u64)
            .read_line(line)
            .map_err(|e| bad(400, format!("can't read the request: {e}")))?;
        head += n;
        if n == 0 || !line.ends_with('\n') {
            return Err(if head >= MAX_HEAD {
                bad(431, "the request's headers are too long")
            } else {
                bad(400, "the request ended early")
            });
        }
        line.truncate(line.trim_end_matches(['\r', '\n']).len());
        Ok(())
    };
    next_line(&mut line)?;
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad(400, format!("not an HTTP request line: `{line}`")));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(bad(400, format!("unsupported HTTP version `{version}`")));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut request = Request {
        method: method.to_string(),
        path: path.to_string(),
        query: parse_query(query)?,
        host: None,
        body: Vec::new(),
    };
    let mut length = None;
    loop {
        next_line(&mut line)?;
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(bad(400, format!("not a header: `{line}`")));
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            let n: usize = value
                .parse()
                .map_err(|_| bad(400, format!("bad Content-Length `{value}`")))?;
            length = Some(n);
        } else if name.eq_ignore_ascii_case("host") {
            request.host = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(bad(400, "send the body with a Content-Length, not a Transfer-Encoding"));
        }
    }
    let length = length.unwrap_or(0);
    if length > MAX_BODY {
        return Err(bad(413, format!("the page is over {} MB", MAX_BODY >> 20)));
    }
    request.body = vec![0; length];
    reader
        .read_exact(&mut request.body)
        .map_err(|e| bad(400, format!("can't read the request's body: {e}")))?;
    Ok(request)
}

/// Splits `a=1&b=two` into pairs, decoding `%XX` and `+`.
fn parse_query(query: &str) -> Result<Vec<(String, String)>, HttpError> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            Ok((percent_decode(k)?, percent_decode(v)?))
        })
        .collect()
}

fn percent_decode(s: &str) -> Result<String, HttpError> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = bytes
                    .get(i + 1..i + 3)
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .ok_or_else(|| bad(400, format!("bad escape in the query: `{s}`")))?;
                out.push(hex);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).map_err(|_| bad(400, format!("the query isn't UTF-8: `{s}`")))
}

/// What a render request asks for.
#[derive(Debug, PartialEq)]
struct Params {
    /// What diagnostics call the page.
    name: String,
    /// The viewport in CSS pixels; the page grows taller than `height` to fit.
    width: f32,
    height: f32,
    /// Device pixels per CSS pixel.
    scale: f32,
    /// Seconds into the page's animations.
    time: f64,
    /// Draw with the CPU reference renderer even when there's a GPU.
    cpu: bool,
    /// Find font families among the fonts installed here.
    system_fonts: bool,
}

impl Params {
    fn parse(query: &[(String, String)]) -> Result<Params, String> {
        let mut p = Params {
            name: "page.html".into(),
            width: 800.0,
            height: 600.0,
            scale: 1.0,
            time: 0.0,
            cpu: false,
            system_fonts: false,
        };
        fn number<T: std::str::FromStr + PartialOrd + Copy + std::fmt::Display>(
            key: &str,
            value: &str,
            min: T,
            max: T,
        ) -> Result<T, String> {
            value
                .parse::<T>()
                .ok()
                .filter(|v| *v >= min && *v <= max)
                .ok_or_else(|| format!("bad `{key}` `{value}`: expected a number from {min} to {max}"))
        }
        for (key, value) in query {
            match key.as_str() {
                "name" if !value.is_empty() => p.name = value.clone(),
                "width" => p.width = number(key, value, 1.0, 4096.0)?,
                "height" => p.height = number(key, value, 1.0, 4096.0)?,
                "scale" => p.scale = number(key, value, 0.25, 4.0)?,
                "time" => p.time = number(key, value, 0.0, 86400.0)?,
                "cpu" => p.cpu = value == "1" || value == "true",
                "system" => p.system_fonts = value == "1" || value == "true",
                _ => return Err(format!("unknown parameter `{key}`")),
            }
        }
        Ok(p)
    }
}

/// A drawn page.
struct Rendered {
    png: Vec<u8>,
    width: u32,
    height: u32,
    scale: f32,
    gpu: bool,
    /// Milliseconds parsing, styling, laying out and painting; drawing; and encoding the PNG.
    layout_ms: f64,
    draw_ms: f64,
    encode_ms: f64,
    /// The diagnostics, as `sprig check --json` prints them.
    diagnostics: String,
    /// What the playground itself has to say about the render.
    notes: Vec<String>,
    /// Whether an animation or transition is still running at the time drawn: the page plays by itself then.
    animating: bool,
}

impl Rendered {
    fn json(&self) -> String {
        let notes: Vec<String> = self.notes.iter().map(|n| json_string(n)).collect();
        format!(
            "{{\"png\":\"{}\",\"width\":{},\"height\":{},\"scale\":{},\"renderer\":\"{}\",\"layout_ms\":{:.3},\
             \"draw_ms\":{:.3},\"encode_ms\":{:.3},\"animating\":{},\"notes\":[{}],\"diagnostics\":{}}}",
            base64(&self.png),
            self.width,
            self.height,
            self.scale,
            if self.gpu { "gpu" } else { "cpu" },
            self.layout_ms,
            self.draw_ms,
            self.encode_ms,
            self.animating,
            notes.join(","),
            self.diagnostics
        )
    }
}

/// Draws `html` as `params` asks, on `gpu` if there is one.
fn render(html: &str, params: &Params, gpu: Option<&mut Gpu>) -> Result<Rendered, String> {
    let gpu = gpu.filter(|_| !params.cpu);
    let start = Instant::now();
    let mut doc = samples::document(&params.name, html);
    doc.set_system_fonts(params.system_fonts);
    doc.set_effects(effects());
    doc.load_links_with(|href| file(href).map(|css| (href.to_string(), css.to_string())));
    doc.load_animations_with(|src| file(src).map(str::to_string));
    doc.set_time(params.time);
    // A page built from Rust is built for one frame here: the server keeps no state between requests, so it's
    // a still. The web build runs the app every frame, and it answers input there.
    if let Some(mut app) = samples::app(&params.name, &mut doc) {
        app.frame(&mut doc, params.time);
    }
    let mut frame = doc.frame(Viewport {
        width: params.width,
        height: params.height,
        auto_height: true,
    });
    let mut diagnostics = doc.diagnostics();
    diagnostics.extend(frame.diagnostics.iter().cloned());
    let layout_ms = ms(start);

    let mut notes = Vec::new();
    let max_side = gpu.as_ref().map_or(MAX_SIDE, |g| g.max_side()) as f32;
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
    let on_gpu = gpu.is_some();
    let mut image = match gpu {
        Some(gpu) => gpu
            .renderer
            .render_image(&gpu.device, &gpu.queue, &frame.display_list, doc.engine_mut()),
        // Already scaled.
        None => doc.render(&frame, 1.0),
    };
    // On white, as a browser shows a page.
    image.over(sprig::style::values::Color::WHITE);
    let draw_ms = ms(start);

    let start = Instant::now();
    let mut png = Vec::new();
    crate::encode_png(
        &mut png,
        image.width,
        image.height,
        &image.pixels,
        png::Compression::Fast,
    )?;
    Ok(Rendered {
        png,
        width: image.width,
        height: image.height,
        scale,
        gpu: on_gpu,
        layout_ms,
        draw_ms,
        encode_ms: ms(start),
        diagnostics: doc.render_diagnostics_json(&diagnostics),
        notes,
        animating: doc.is_animating(),
    })
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples::{SAMPLES, inline_links};

    fn read(raw: &str) -> Result<Request, HttpError> {
        read_request(&mut std::io::Cursor::new(raw.as_bytes().to_vec()))
    }

    #[test]
    fn reads_a_render_request() {
        let body = "<p>hi</p>";
        let raw = format!(
            "POST /render?width=640&height=480&scale=1.5&name=my%20page.html HTTP/1.1\r\nHost: 127.0.0.1:8642\r\n\
             content-length: {}\r\n\r\n{body}",
            body.len()
        );
        let r = read(&raw).unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.path, "/render");
        assert_eq!(r.host.as_deref(), Some("127.0.0.1:8642"));
        assert_eq!(r.body, body.as_bytes());
        let p = Params::parse(&r.query).unwrap();
        assert_eq!(
            p,
            Params {
                name: "my page.html".into(),
                width: 640.0,
                height: 480.0,
                scale: 1.5,
                time: 0.0,
                cpu: false,
                system_fonts: false,
            }
        );
    }

    #[test]
    fn turns_away_bad_requests() {
        assert_eq!(read("").unwrap_err().status, 400);
        assert_eq!(read("GET /\r\n\r\n").unwrap_err().status, 400);
        assert_eq!(read("GET / HTTP/1.1\r\nHost: x\r\n").unwrap_err().status, 400);
        assert_eq!(read("GET /?a=%zz HTTP/1.1\r\n\r\n").unwrap_err().status, 400);
        assert_eq!(
            read("POST /render HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n")
                .unwrap_err()
                .status,
            413
        );
        assert_eq!(
            read("POST /render HTTP/1.1\r\nContent-Length: 10\r\n\r\nshort")
                .unwrap_err()
                .status,
            400
        );
        let long = format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
        assert_eq!(read(&long).unwrap_err().status, 431);
        let q = |s: &str| Params::parse(&parse_query(s).unwrap());
        assert!(q("width=0").is_err());
        assert!(q("scale=nan").is_err());
        assert!(q("height=9e9").is_err());
        assert!(q("colour=red").is_err());
    }

    #[test]
    fn only_answers_to_this_machine() {
        let state = State {
            gpu: Mutex::new(None),
            page: String::new(),
            port: 8642,
        };
        let get = |host: &str| {
            let raw = format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n");
            respond(&read(&raw).unwrap(), &state).status
        };
        assert_eq!(get("127.0.0.1:8642"), 200);
        assert_eq!(get("localhost:8642"), 200);
        assert_eq!(get("evil.example:8642"), 403);
        assert_eq!(get("127.0.0.1:9999"), 403);
    }

    #[test]
    fn renders_a_page_with_its_diagnostics() {
        let params = Params::parse(&parse_query("width=200&height=100&scale=2&cpu=1").unwrap()).unwrap();
        let r = render(
            "<div style=\"height: 40px; background: red; colr: blue\"></div>",
            &params,
            None,
        )
        .unwrap();
        assert!(!r.gpu);
        assert_eq!(r.png[..8], *b"\x89PNG\r\n\x1a\n");
        assert_eq!((r.width, r.height), (400, 200));
        assert!(r.diagnostics.contains("\"unknown-property\""), "{}", r.diagnostics);
        assert!(r.diagnostics.contains("\"line\":1"), "{}", r.diagnostics);
        assert!(r.notes.is_empty());
        let json = r.json();
        assert!(json.starts_with("{\"png\":\"iVBORw0KGgo"), "{}", &json[..40]);
    }

    #[test]
    fn says_when_the_page_is_cut_off() {
        let params = Params::parse(&parse_query("width=100&height=100&cpu=1").unwrap()).unwrap();
        let r = render("<div style=\"height: 9000px\"></div>", &params, None).unwrap();
        assert_eq!(r.height, MAX_SIDE);
        assert_eq!(r.notes.len(), 1, "{:?}", r.notes);
    }

    #[test]
    fn every_sample_draws_without_errors() {
        let params = Params::parse(&parse_query("width=900&height=600&cpu=1").unwrap()).unwrap();
        for (name, html) in SAMPLES {
            let html = inline_links(html);
            assert!(!html.contains("<link"), "{name} still links a file");
            let r = render(&html, &params, None).unwrap();
            assert!(!r.diagnostics.contains("\"error\""), "{name}: {}", r.diagnostics);
        }
        let page = page_html();
        assert!(!page.contains("/*SAMPLES*/"));
        assert!(!page.contains("/*SPEC*/"));
        assert!(page.contains("\"flex-cards.html\""));
    }

    #[test]
    fn one_gpu_renderer_draws_page_after_page() {
        let Some(mut gpu) = Gpu::new() else { return };
        let gpu_params = Params::parse(&parse_query("width=300&height=200").unwrap()).unwrap();
        let cpu_params = Params::parse(&parse_query("width=300&height=200&cpu=1").unwrap()).unwrap();
        for html in [
            "<p style=\"color: teal\">first page</p>",
            "<h1>second</h1><div style=\"height: 400px; background: navy\"></div>",
        ] {
            let on_gpu = render(html, &gpu_params, Some(&mut gpu)).unwrap();
            let on_cpu = render(html, &cpu_params, Some(&mut gpu)).unwrap();
            assert!(on_gpu.gpu && !on_cpu.gpu);
            assert_eq!((on_gpu.width, on_gpu.height), (on_cpu.width, on_cpu.height), "{html}");
        }
    }

    #[test]
    fn missing_files_are_reported() {
        let params = Params::parse(&[]).unwrap();
        let r = render(
            "<link rel=\"stylesheet\" href=\"nope.css\"><lottie src=\"nope.json\"></lottie>",
            &params,
            None,
        )
        .unwrap();
        assert!(r.diagnostics.contains("missing-stylesheet"), "{}", r.diagnostics);
        assert!(r.diagnostics.contains("missing-animation"), "{}", r.diagnostics);
    }

    #[test]
    fn serves_the_font_and_linked_files() {
        let state = State {
            gpu: Mutex::new(None),
            page: String::new(),
            port: 8642,
        };
        let get = |path: &str| {
            let raw = format!(
                "GET {path} HTTP/1.1
Host: 127.0.0.1:8642

"
            );
            respond(&read(&raw).unwrap(), &state)
        };
        let font = get("/fonts/InterVariable.ttf");
        assert_eq!((font.status, font.content_type), (200, "font/ttf"));
        assert_eq!(font.body, sprig::text::INTER);
        assert_eq!(get("/dashboard.css").content_type, "text/css; charset=utf-8");
        assert_eq!(get("/fonts/missing.ttf").status, 404);
    }

    #[test]
    fn exports_a_site_that_draws_in_the_browser() {
        let dir = std::env::temp_dir().join(format!("sprig-playground-export-{}", std::process::id()));
        export(&dir).unwrap();
        let index = std::fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(index.contains("const BACKEND = \"wasm\";"));
        assert!(!index.contains("/*SAMPLES*/"));
        for name in [
            "fonts/InterVariable.ttf",
            "fonts/Inter-OFL.txt",
            "dashboard.css",
            "loader.json",
        ] {
            assert!(dir.join(name).is_file(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe, 0xfd]), "//79");
    }
}

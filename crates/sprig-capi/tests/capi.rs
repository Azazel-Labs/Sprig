//! The C API called as a C program calls it: through the extern functions, with raw pointers. Also checks that the
//! committed header is current and that the contract's numbers are the shaders' own.

#![allow(unsafe_code)]

use std::path::Path;

use sprig_capi::density::*;
use sprig_capi::document::*;
use sprig_capi::drag::*;
use sprig_capi::ffi::*;
use sprig_capi::input::*;
use sprig_capi::records::*;
use sprig_capi::render::*;
use sprig_capi::shaders::*;

/// A page with a button that changes color on hover, a text field, a faded box and an isolated layer.
const PAGE: &str = r#"<!doctype html>
<html><head><style>
body { margin: 0; background: #20242c; color: #eeeeee; font: 16px sans-serif; }
#go { position: absolute; left: 20px; top: 20px; width: 120px; height: 40px; background: #33aa66;
      border: 2px solid #ffffff; border-radius: 8px; color: #ffffff; }
#go:hover { background: #cc6633; }
#name { position: absolute; left: 20px; top: 80px; width: 160px; height: 24px; }
.faded { position: absolute; left: 20px; top: 130px; width: 200px; height: 40px; background: #4455aa; opacity: 0.5; }
.layer { position: absolute; left: 240px; top: 130px; width: 60px; height: 40px; background: #aa4455;
         isolation: isolate; opacity: 0.75; }
</style></head><body>
<button id="go">Go</button>
<input id="name">
<div class="faded">Faded</div>
<div class="layer"><span>Layer</span></div>
</body></html>"#;

/// The bytes of a string Sprig returned.
fn text(s: SprigStr) -> String {
    if s.ptr.is_null() {
        return String::new();
    }
    // SAFETY: Sprig returns `len` readable bytes at `ptr`, valid until the next call that the function's docs
    // name, and this copies them at once.
    let bytes = unsafe { std::slice::from_raw_parts(s.ptr.cast::<u8>(), s.len) };
    String::from_utf8(bytes.to_vec()).expect("UTF-8")
}

/// An array Sprig returned, copied.
fn array<T: Copy>(ptr: *const T, count: usize) -> Vec<T> {
    if count == 0 {
        return Vec::new();
    }
    // SAFETY: Sprig returns `count` records at `ptr`, valid until the next call on the core, and this copies them
    // at once.
    unsafe { std::slice::from_raw_parts(ptr, count) }.to_vec()
}

/// A document made from `html`, updated once at 400 by 240 pixels, scale 1.
fn page(html: &str) -> *mut SprigDocument {
    // SAFETY: the HTML is `len` readable bytes.
    let doc = unsafe { sprig_document_from_html(html.as_ptr().cast(), html.len()) };
    assert!(!doc.is_null(), "{}", text(sprig_last_error()));
    // SAFETY: `doc` is live.
    assert_eq!(unsafe { sprig_document_update(doc, 400, 240, 1.0) }, SPRIG_DAMAGE_FULL);
    doc
}

/// A pretend GPU: the backend's buffers and atlas, filled the way the contract says.
struct Gpu {
    buffers: Vec<Vec<u8>>,
    atlas: Vec<u8>,
    atlas_size: u32,
}

impl Gpu {
    fn new() -> Self {
        Self {
            buffers: vec![Vec::new(); SPRIG_BUFFER_COUNT as usize],
            atlas: Vec::new(),
            atlas_size: 0,
        }
    }

    /// Steps 1 and 2 of the contract: grows the buffers and atlas, copies the writes, clears them.
    fn upload(&mut self, core: *mut SprigCore) {
        // SAFETY: `core` is live, and each array is copied before the next call on it.
        unsafe {
            for b in 0..SPRIG_BUFFER_COUNT {
                let capacity = sprig_core_capacity(core, b) as usize;
                if self.buffers[b as usize].len() < capacity {
                    self.buffers[b as usize] = vec![0; capacity];
                }
            }
            let size = sprig_core_atlas_size(core);
            if size != self.atlas_size {
                self.atlas = vec![0; size as usize * size as usize];
                self.atlas_size = size;
            }
            let mut count = 0;
            for w in array(sprig_core_atlas_writes(core, &mut count), count) {
                assert_eq!(w.len, w.width as usize * w.height as usize);
                assert!(
                    w.x + w.width <= size && w.y + w.height <= size,
                    "an atlas write past the atlas"
                );
                let pixels = std::slice::from_raw_parts(w.pixels, w.len);
                for row in 0..w.height as usize {
                    let at = (w.y as usize + row) * size as usize + w.x as usize;
                    let from = row * w.width as usize;
                    self.atlas[at..at + w.width as usize].copy_from_slice(&pixels[from..from + w.width as usize]);
                }
            }
            for w in array(sprig_core_writes(core, &mut count), count) {
                assert!(w.buffer < SPRIG_BUFFER_COUNT);
                assert_eq!(w.offset % 4, 0);
                assert_eq!(w.len % 4, 0);
                let buffer = &mut self.buffers[w.buffer as usize];
                let at = w.offset as usize;
                assert!(
                    at + w.len <= buffer.len(),
                    "a write past buffer {}'s capacity",
                    w.buffer
                );
                buffer[at..at + w.len].copy_from_slice(std::slice::from_raw_parts(w.data, w.len));
            }
            assert_eq!(sprig_core_clear_writes(core), SPRIG_OK);
            assert!(!sprig_core_writes(core, &mut count).is_null());
            assert_eq!(count, 0);
        }
    }

    /// The instances the passes draw: one past the last.
    fn drawn(core: *mut SprigCore) -> u32 {
        let mut end = 0;
        // SAFETY: `core` is live.
        unsafe {
            for p in 0..sprig_core_pass_count(core) {
                let mut count = 0;
                for item in array(sprig_core_pass_items(core, p, &mut count), count) {
                    end = end.max(item.end);
                }
            }
        }
        end
    }
}

/// The pointer at the middle of element `id`, in target pixels.
fn middle(doc: *mut SprigDocument, id: &str) -> (SprigNode, f32, f32) {
    let mut r = SprigRect {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };
    // SAFETY: `doc` is live, `id` is `len` readable bytes and `r` writable.
    unsafe {
        let node = sprig_document_element(doc, id.as_ptr().cast(), id.len());
        assert_ne!(node, SPRIG_NO_NODE, "no #{id}");
        assert_eq!(sprig_document_element_rect(doc, node, &mut r), SPRIG_OK);
        (node, r.x + r.width / 2.0, r.y + r.height / 2.0)
    }
}

#[test]
fn the_header_and_hlsl_are_current() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let made = sprig_capi_gen::outputs(dir).expect("the header and shaders generate");
    for (path, contents) in &made {
        let committed = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            committed.replace("\r\n", "\n") == *contents,
            "{} is stale: run `cargo run -p sprig-capi-gen` and commit it",
            path.display()
        );
    }
    let functions = sprig_capi_gen::functions(&made[0].1);
    assert!(functions.iter().any(|f| f == "sprig_core_update"), "{functions:?}");
}

#[test]
fn versions_are_given() {
    assert_eq!(sprig_abi_version(), sprig_capi::SPRIG_ABI_VERSION);
    let version = sprig_version();
    assert_eq!(text(version), env!("CARGO_PKG_VERSION"));
    // SAFETY: the string is followed by a NUL byte that `len` doesn't count.
    assert_eq!(unsafe { *version.ptr.add(version.len) }, 0);
    let shader = sprig_shader_wgsl();
    assert!(text(shader).contains("fn fs("));
    // SAFETY: as above.
    assert_eq!(unsafe { *shader.ptr.add(shader.len) }, 0);
    assert!(text(sprig_fx_shader_wgsl()).contains("fn fs("));
    // The math alone, in WGSL and HLSL, and the HLSL bindings that complete it.
    for (core, entry) in [
        (sprig_shader_wgsl_core(), "fn sprig_fragment("),
        (sprig_fx_shader_wgsl_core(), "fn sprig_fx_fragment("),
    ] {
        let core = text(core);
        assert!(core.contains(entry) && !core.contains("@fragment") && !core.contains("@group"));
    }
    for (core, bindings, entry) in [
        (
            sprig_shader_hlsl(),
            sprig_shader_hlsl_bindings(),
            "float4 sprig_fragment(Varyings",
        ),
        (
            sprig_fx_shader_hlsl(),
            sprig_fx_shader_hlsl_bindings(),
            "float4 sprig_fx_fragment(Vary",
        ),
    ] {
        // SAFETY: as above.
        assert_eq!(unsafe { *core.ptr.add(core.len) }, 0);
        let (core, bindings) = (text(core), text(bindings));
        assert!(core.contains(entry) && !core.contains("register("), "{core}");
        assert!(bindings.contains("float4 fs(") && bindings.contains("register(b0, space0)"));
    }
}

#[test]
fn null_handles_fail_without_crashing() {
    let mut count = 7;
    // SAFETY: null handles are allowed everywhere; `count` is writable.
    unsafe {
        assert_eq!(
            sprig_document_update(std::ptr::null_mut(), 10, 10, 1.0),
            SPRIG_DAMAGE_ERROR
        );
        assert_eq!(sprig_last_status(), SPRIG_ERROR_NULL);
        assert!(text(sprig_last_error()).contains("document"));
        assert_eq!(
            sprig_core_update(std::ptr::null_mut(), std::ptr::null_mut()),
            SPRIG_ERROR_NULL
        );
        assert!(sprig_core_writes(std::ptr::null_mut(), &mut count).is_null());
        assert_eq!(count, 0);
        assert_eq!(sprig_core_pass_count(std::ptr::null_mut()), 0);
        let response = sprig_document_pointer_move(std::ptr::null_mut(), 1.0, 1.0);
        assert!(!response.taken);
        assert_eq!(response.outcome, SPRIG_OUTCOME_IGNORED);
        sprig_document_free(std::ptr::null_mut());
        sprig_core_free(std::ptr::null_mut());
        sprig_image_free(std::ptr::null_mut());

        let core = sprig_core_new(4096);
        assert_eq!(sprig_core_update(core, std::ptr::null_mut()), SPRIG_ERROR_NULL);
        assert!(!sprig_core_writes(core, std::ptr::null_mut()).is_null());
        sprig_core_free(core);
    }
}

#[test]
fn bad_strings_are_errors() {
    let bad = b"<p>\xff\xfe</p>";
    // SAFETY: each string is as many readable bytes as its length says, or NUL-terminated for `SPRIG_NUL`.
    unsafe {
        assert!(sprig_document_from_html(bad.as_ptr().cast(), bad.len()).is_null());
        assert_eq!(sprig_last_status(), SPRIG_ERROR_UTF8);
        assert!(!text(sprig_last_error()).is_empty());
        assert!(sprig_document_from_html(std::ptr::null(), 5).is_null());
        assert_eq!(sprig_last_status(), SPRIG_ERROR_NULL);
        let missing = "no/such/page.html";
        assert!(sprig_document_open(missing.as_ptr().cast(), missing.len()).is_null());
        assert_eq!(sprig_last_status(), SPRIG_ERROR_IO);

        let doc = sprig_document_from_html(c"<p id=\"p\">Hi</p>".as_ptr(), SPRIG_NUL);
        assert!(!doc.is_null());
        let p = sprig_document_element(doc, c"p".as_ptr(), SPRIG_NUL);
        assert_ne!(p, SPRIG_NO_NODE);
        assert_eq!(
            sprig_document_set_text(doc, p, bad.as_ptr().cast(), bad.len()),
            SPRIG_ERROR_UTF8
        );
        assert_eq!(
            sprig_document_set_text(doc, 999_999, c"x".as_ptr(), SPRIG_NUL),
            SPRIG_ERROR_RANGE
        );
        sprig_document_free(doc);
    }
}

#[test]
fn a_core_needs_an_updated_document() {
    // SAFETY: the handles are live until freed.
    unsafe {
        let doc = sprig_document_from_html(c"<p>Hi</p>".as_ptr(), SPRIG_NUL);
        let core = sprig_core_new(4096);
        assert_eq!(sprig_core_update(core, doc), SPRIG_ERROR_STATE);
        assert!(!sprig_core_is_prepared(core));
        assert_eq!(sprig_document_update(doc, 100, 50, 1.0), SPRIG_DAMAGE_FULL);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        assert!(sprig_core_is_prepared(core));
        let view = sprig_core_view(core);
        assert_eq!((view.width, view.height, view.x, view.y), (100, 50, 0.0, 0.0));
        sprig_core_free(core);
        sprig_document_free(doc);
    }
}

/// Parses `const NAME: u32 = N;` from a shader.
fn wgsl_consts(src: &str) -> Vec<(String, u32)> {
    src.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("const ")?;
            let (name, rest) = rest.split_once(": u32 = ")?;
            let value = rest.trim_end_matches(';').trim_end_matches('u');
            let value = match value.strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => value.parse().ok()?,
            };
            Some((name.to_string(), value))
        })
        .collect()
}

/// Parses `@group(g) @binding(b) var... name: type;` from a shader.
fn wgsl_bindings(src: &str) -> Vec<(u32, u32, String)> {
    src.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("@group(")?;
            let (group, rest) = rest.split_once(") @binding(")?;
            let (binding, rest) = rest.split_once(") var")?;
            let name = rest.split(':').next()?.rsplit([' ', '>']).next()?;
            Some((group.parse().ok()?, binding.parse().ok()?, name.to_string()))
        })
        .collect()
}

/// The size of a WGSL struct of scalars and vectors, as a storage or uniform buffer lays it out.
fn wgsl_size(src: &str, name: &str) -> u32 {
    let start = src
        .find(&format!("struct {name} {{"))
        .unwrap_or_else(|| panic!("no struct {name}"));
    let body = &src[start..src[start..].find('}').map(|e| start + e).unwrap()];
    let (mut size, mut align) = (0u32, 4u32);
    for line in body.lines().skip(1) {
        let line = line.trim();
        if line.starts_with("//") || !line.contains(':') {
            continue;
        }
        let ty = line.rsplit(':').next().unwrap().trim().trim_end_matches(',');
        let (s, a) = match ty {
            "u32" | "f32" | "i32" => (4, 4),
            "vec2<f32>" | "vec2<u32>" => (8, 8),
            "vec4<f32>" | "vec4<u32>" => (16, 16),
            other => panic!("struct {name}: unknown type {other}"),
        };
        size = size.next_multiple_of(a) + s;
        align = align.max(a);
    }
    size.next_multiple_of(align)
}

#[test]
fn the_contract_matches_the_shaders() {
    let paint = text(sprig_shader_wgsl());
    let consts = wgsl_consts(&paint);
    let theirs = |name: &str| {
        consts
            .iter()
            .find(|(n, _)| n == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .1
    };
    for (name, ours) in [
        ("FILL", SPRIG_KIND_FILL),
        ("LINEAR", SPRIG_KIND_LINEAR),
        ("RADIAL", SPRIG_KIND_RADIAL),
        ("BORDER", SPRIG_KIND_BORDER),
        ("SHADOW", SPRIG_KIND_SHADOW),
        ("INSET", SPRIG_KIND_INSET),
        ("GLYPH", SPRIG_KIND_GLYPH),
        ("LAYER", SPRIG_KIND_LAYER),
        ("HOST", SPRIG_KIND_HOST),
        ("MASKED", SPRIG_KIND_MASKED),
        ("CONIC", SPRIG_KIND_CONIC),
        ("IMAGE", SPRIG_KIND_IMAGE),
        ("BLUR", SPRIG_KIND_BLUR),
        ("FIELD", SPRIG_KIND_FIELD),
        ("BLUR_DOWN", SPRIG_BLUR_DOWN),
        ("LAYER_MATRIX", SPRIG_LAYER_MATRIX),
        ("IMAGE_NEAREST", SPRIG_IMAGE_NEAREST),
        ("IMAGE_REPEAT_X", SPRIG_IMAGE_REPEAT_X),
        ("IMAGE_REPEAT_Y", SPRIG_IMAGE_REPEAT_Y),
        ("IMAGE_JOIN_TOP", SPRIG_IMAGE_JOIN_TOP),
        ("IMAGE_JOIN_RIGHT", SPRIG_IMAGE_JOIN_TOP << 1),
        ("IMAGE_JOIN_BOTTOM", SPRIG_IMAGE_JOIN_TOP << 2),
        ("IMAGE_JOIN_LEFT", SPRIG_IMAGE_JOIN_TOP << 3),
        ("BARE_GLYPH", SPRIG_KIND_BARE_GLYPH),
        ("ONE_COLOR", SPRIG_BORDER_ONE_COLOR),
        ("DOTTED", SPRIG_BORDER_DOTTED),
        ("REPEATING", SPRIG_GRADIENT_REPEATING),
        ("TILED", SPRIG_GRADIENT_TILED),
        ("TILE_X", SPRIG_GRADIENT_TILE_X),
        ("TILE_Y", SPRIG_GRADIENT_TILE_Y),
        ("FADES", SPRIG_CLIP_FADES),
        ("ANIMATION", SPRIG_TRACK_ANIMATION),
    ] {
        assert_eq!(theirs(name), ours, "the shader's {name}");
    }

    let bindings = wgsl_bindings(&paint);
    for (name, group, binding) in [
        ("g", SPRIG_GROUP_PAINT, SPRIG_BINDING_GLOBALS),
        ("clips", SPRIG_GROUP_PAINT, SPRIG_BINDING_CLIPS),
        ("stops", SPRIG_GROUP_PAINT, SPRIG_BINDING_STOPS),
        ("atlas", SPRIG_GROUP_PAINT, SPRIG_BINDING_ATLAS),
        ("xforms", SPRIG_GROUP_PAINT, SPRIG_BINDING_XFORMS),
        ("colds", SPRIG_GROUP_PAINT, SPRIG_BINDING_COLDS),
        ("images", SPRIG_GROUP_PAINT, SPRIG_BINDING_IMAGES),
        ("layer", SPRIG_GROUP_LAYER, SPRIG_BINDING_LAYER),
        ("mask_layer", SPRIG_GROUP_LAYER, SPRIG_BINDING_MASK_LAYER),
    ] {
        assert!(
            bindings.contains(&(group, binding, name.to_string())),
            "{name} isn't at {group}/{binding}: {bindings:?}"
        );
    }
    assert_eq!(bindings.len(), 9, "{bindings:?}");
    for (location, field) in [
        (SPRIG_LOCATION_RECT, "rect"),
        (SPRIG_LOCATION_HEAD, "head"),
        (SPRIG_LOCATION_COLOR, "color"),
    ] {
        assert!(
            paint.contains(&format!("@location({location}) {field}:")),
            "{field} isn't at location {location}"
        );
    }

    assert_eq!(wgsl_size(&paint, "Cold"), size_of::<SprigCold>() as u32);
    assert_eq!(wgsl_size(&paint, "Track"), size_of::<SprigTrack>() as u32);
    assert_eq!(wgsl_size(&paint, "Clip"), size_of::<SprigClip>() as u32);
    assert_eq!(wgsl_size(&paint, "Xform"), size_of::<SprigXform>() as u32);
    assert_eq!(wgsl_size(&paint, "Stop"), size_of::<SprigStop>() as u32);
    assert!(wgsl_size(&paint, "Globals") <= SPRIG_GLOBALS_SIZE);
    assert_eq!(size_of::<SprigGlobals>() as u32, SPRIG_GLOBALS_SIZE);

    let fx = text(sprig_fx_shader_wgsl());
    assert_eq!(wgsl_bindings(&fx), vec![(0, SPRIG_FX_BINDING_GLOBALS, "g".to_string())]);
    assert_eq!(wgsl_size(&fx, "Globals"), SPRIG_FX_GLOBALS_SIZE);
    for location in 0..5 {
        assert!(
            fx.contains(&format!("@location({location}) ")),
            "the effect shader has no location {location}"
        );
    }
}

#[test]
fn updates_replay_to_what_a_fresh_core_writes() {
    let doc = page(PAGE);
    // SAFETY: the handles are live until freed.
    unsafe {
        let core = sprig_core_new(4096);
        let mut gpu = Gpu::new();
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        gpu.upload(core);
        assert!(Gpu::drawn(core) > 0);

        // Hover the button: a paint, which the core patches in place.
        let (_, x, y) = middle(doc, "go");
        sprig_document_pointer_move(doc, x, y);
        assert_eq!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_PAINT);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        let patched = sprig_core_uploaded(core);
        gpu.upload(core);

        // The same frame from scratch.
        let fresh = sprig_core_new(4096);
        let mut again = Gpu::new();
        assert_eq!(sprig_core_update(fresh, doc), SPRIG_OK);
        assert!(sprig_core_uploaded(fresh) > patched, "the patch rewrote everything");
        again.upload(fresh);

        let drawn = Gpu::drawn(core) as usize;
        assert_eq!(drawn, Gpu::drawn(fresh) as usize);
        for (buffer, stride) in [
            (SPRIG_BUFFER_INSTANCES, SPRIG_INSTANCE_STRIDE),
            (SPRIG_BUFFER_COLORS, SPRIG_COLOR_STRIDE),
        ] {
            let bytes = drawn * stride as usize;
            assert!(
                gpu.buffers[buffer as usize][..bytes] == again.buffers[buffer as usize][..bytes],
                "buffer {buffer} differs after the patch"
            );
        }
        assert_eq!(sprig_core_pass_count(core), sprig_core_pass_count(fresh));

        // Nothing changed: nothing to do but the clock.
        assert_eq!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_NONE);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        let mut count = 0;
        let writes = array(sprig_core_writes(core, &mut count), count);
        assert!(
            writes.iter().all(|w| w.buffer == SPRIG_BUFFER_COLDS && w.len <= 16),
            "{count} writes"
        );

        // A new scale is a full build, whatever the document's damage; a new size moves the view.
        sprig_document_update(doc, 600, 400, 2.0);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        assert!(sprig_core_uploaded(core) > patched);
        gpu.upload(core);
        sprig_document_update(doc, 300, 200, 1.0);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        gpu.upload(core);
        let view = sprig_core_view(core);
        assert_eq!((view.width, view.height), (300, 200));

        // A view of its own, then back to the document's.
        assert_eq!(sprig_core_set_view(core, 100, 80, 10.0, 20.0), SPRIG_OK);
        let mut pass = std::mem::zeroed::<SprigPass>();
        assert_eq!(sprig_core_pass(core, 0, &mut pass), SPRIG_OK);
        assert_eq!(pass.frame_size, [100, 80]);
        assert_eq!(pass.frame_origin, [10.0, 20.0]);
        gpu.upload(core);
        let globals = &gpu.buffers[SPRIG_BUFFER_GLOBALS as usize][pass.globals_offset as usize..];
        let size = f32::from_le_bytes(globals[0..4].try_into().unwrap());
        let origin_y = f32::from_le_bytes(globals[12..16].try_into().unwrap());
        assert_eq!((size, origin_y), (100.0, 20.0));
        assert_eq!(sprig_core_set_view(core, 0, 0, 0.0, 0.0), SPRIG_OK);
        assert_eq!(sprig_core_view(core).width, 300);

        let canvas = sprig_core_canvas(core);
        assert!(canvas.a > 0.99, "the body's background is the canvas");
        let stats = sprig_core_atlas_stats(core);
        assert_eq!(stats.size, sprig_core_atlas_size(core));
        assert!(stats.masks > 0, "the text's glyphs are in the atlas");

        sprig_core_free(fresh);
        sprig_core_free(core);
        sprig_document_free(doc);
    }
}

#[test]
fn passes_and_items_hang_together() {
    let doc = page(PAGE);
    // SAFETY: the handles are live until freed.
    unsafe {
        let core = sprig_core_new(4096);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        let instances = (sprig_core_capacity(core, SPRIG_BUFFER_INSTANCES) / SPRIG_INSTANCE_STRIDE as u64) as u32;
        let mut count = 0;
        let targets = array(sprig_core_targets(core, &mut count), count);
        let passes = sprig_core_pass_count(core);
        assert!(passes >= 2, "the isolated layer has a pass of its own");
        assert!(!targets.is_empty());
        let mut layers = 0;
        for p in 0..passes {
            let mut pass = std::mem::zeroed::<SprigPass>();
            assert_eq!(sprig_core_pass(core, p, &mut pass), SPRIG_OK);
            assert_eq!(pass.globals_offset, p * SPRIG_GLOBALS_STRIDE);
            if p == 0 {
                assert_eq!((pass.target, pass.composited), (0, 1));
            } else {
                assert!(pass.target as usize <= targets.len());
            }
            let items = array(sprig_core_pass_items(core, p, &mut count), count);
            assert_eq!(items.len(), pass.item_count as usize);
            for item in items {
                assert!(item.first <= item.end && item.end <= instances);
                match item.kind {
                    SPRIG_ITEM_INSTANCES => assert_eq!(item.pass, SPRIG_NO_PASS),
                    SPRIG_ITEM_LAYER => {
                        layers += 1;
                        assert!(item.pass < passes && item.pass != p);
                        assert_eq!(item.end, item.first + 1);
                    }
                    SPRIG_ITEM_MASKED => assert!(item.pass < passes),
                    other => panic!("this page has no item of kind {other}"),
                }
            }
        }
        assert!(layers >= 1);

        let mut pass = std::mem::zeroed::<SprigPass>();
        assert_eq!(sprig_core_pass(core, passes, &mut pass), SPRIG_ERROR_RANGE);
        assert!(sprig_core_pass_items(core, passes, &mut count).is_null());
        let mut host = std::mem::zeroed::<SprigHostPlace>();
        assert_eq!(sprig_core_host_place(core, 0, 0, &mut host), SPRIG_ERROR_RANGE);
        let mut effect = std::mem::zeroed::<SprigEffectPlace>();
        assert_eq!(sprig_core_effect_place(core, 0, 0, &mut effect), SPRIG_ERROR_RANGE);
        assert_eq!(sprig_core_capacity(core, SPRIG_BUFFER_COUNT), 0);
        sprig_core_free(core);
        sprig_document_free(doc);
    }
}

#[test]
fn input_comes_back_as_outcomes() {
    let doc = page(PAGE);
    // SAFETY: `doc` is live until freed, and each string is NUL-terminated or as long as its length says.
    unsafe {
        let (go, x, y) = middle(doc, "go");
        assert!(sprig_document_pointer_move(doc, x, y).taken);
        assert!(sprig_document_pointer_down(doc, x, y, SPRIG_BUTTON_PRIMARY).taken);
        let up = sprig_document_pointer_up(doc, x, y, SPRIG_BUTTON_PRIMARY);
        assert_eq!((up.outcome, up.node), (SPRIG_OUTCOME_ACTIVATED, go));
        sprig_document_update(doc, 400, 240, 1.0);

        let (name, x, y) = middle(doc, "name");
        let event = SprigPointerEvent {
            phase: SPRIG_PHASE_DOWN,
            kind: SPRIG_POINTER_MOUSE,
            button: SPRIG_BUTTON_PRIMARY,
            id: 0,
            x,
            y,
            pressure: 0.5,
            time: -1.0,
        };
        let down = sprig_document_pointer_event(doc, &event);
        assert!(down.taken);
        sprig_document_pointer_event(
            doc,
            &SprigPointerEvent {
                phase: SPRIG_PHASE_UP,
                pressure: 0.0,
                ..event
            },
        );
        sprig_document_update(doc, 400, 240, 1.0);
        let typed = sprig_document_text(doc, c"hi".as_ptr(), SPRIG_NUL);
        assert_eq!((typed.outcome, typed.node), (SPRIG_OUTCOME_EDITED, name));
        assert_eq!(text(sprig_document_value(doc, name)), "hi");
        let enter = sprig_document_key(
            doc,
            c"Enter".as_ptr(),
            SPRIG_NUL,
            c"Enter".as_ptr(),
            SPRIG_NUL,
            true,
            false,
            0,
        );
        assert_eq!(enter.outcome, SPRIG_OUTCOME_SUBMITTED);
        sprig_document_key(doc, c"Enter".as_ptr(), SPRIG_NUL, std::ptr::null(), 0, false, false, 0);
        assert_ne!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_NONE);

        let wheel = sprig_document_wheel(doc, 0.0, 50.0);
        assert!(wheel.unscrolled_y >= 0.0);
        assert!(!sprig_document_pointer_leave(doc).taken);
        assert_eq!(sprig_document_set_input_user(doc, 0), SPRIG_ERROR_RANGE);
        assert_eq!(sprig_document_set_input_user(doc, 2), SPRIG_OK);
        sprig_document_free(doc);
    }
}

#[test]
fn a_reloaded_page_keeps_what_was_typed() {
    let old = page(PAGE);
    // SAFETY: both documents are live until freed, and each string is NUL-terminated.
    unsafe {
        let (name, x, y) = middle(old, "name");
        sprig_document_pointer_down(old, x, y, SPRIG_BUTTON_PRIMARY);
        sprig_document_pointer_up(old, x, y, SPRIG_BUTTON_PRIMARY);
        sprig_document_text(old, c"kept".as_ptr(), SPRIG_NUL);
        let doc = sprig_document_from_html(PAGE.as_ptr().cast(), PAGE.len());
        assert_eq!(sprig_document_keep_state_from(doc, doc), SPRIG_ERROR_STATE);
        assert_eq!(sprig_document_keep_state_from(doc, old), SPRIG_OK);
        sprig_document_free(old);
        sprig_document_update(doc, 400, 240, 1.0);
        assert_eq!(text(sprig_document_value(doc, name)), "kept");
        let typed = sprig_document_text(doc, c"!".as_ptr(), SPRIG_NUL);
        assert_eq!(
            (typed.outcome, typed.node),
            (SPRIG_OUTCOME_EDITED, name),
            "focus carried over"
        );
        assert_eq!(text(sprig_document_value(doc, name)), "kept!");
        sprig_document_free(doc);
    }
}

#[test]
fn edits_from_the_host_redraw() {
    let doc = page(PAGE);
    // SAFETY: `doc` is live until freed, and each string is NUL-terminated or as long as its length says.
    unsafe {
        let go = sprig_document_element(doc, c"go".as_ptr(), SPRIG_NUL);
        assert_eq!(sprig_document_set_text(doc, go, c"Stop".as_ptr(), SPRIG_NUL), SPRIG_OK);
        assert_ne!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_NONE);
        assert_eq!(
            sprig_document_set_class(doc, go, c"big".as_ptr(), SPRIG_NUL, true),
            SPRIG_OK
        );
        assert_eq!(
            sprig_document_set_attr(doc, go, c"title".as_ptr(), SPRIG_NUL, c"t".as_ptr(), SPRIG_NUL),
            SPRIG_OK
        );
        assert_eq!(
            sprig_document_set_attr(doc, go, c"title".as_ptr(), SPRIG_NUL, std::ptr::null(), 0),
            SPRIG_OK
        );
        let css = "#go { background: #123456; }";
        let name = "host.css";
        let status =
            sprig_document_set_stylesheet(doc, name.as_ptr().cast(), name.len(), css.as_ptr().cast(), css.len());
        assert_eq!(status, SPRIG_OK);
        assert_ne!(sprig_document_update(doc, 400, 240, 1.0), SPRIG_DAMAGE_NONE);
        assert_eq!(sprig_document_set_time(doc, 1.5), SPRIG_OK);
        let (mut w, mut h) = (0.0, 0.0);
        assert_eq!(sprig_document_page_size(doc, &mut w, &mut h), SPRIG_OK);
        assert!(w >= 400.0 && h > 0.0, "{w} by {h}");
        assert_eq!(
            sprig_document_page_size(doc, std::ptr::null_mut(), std::ptr::null_mut()),
            SPRIG_OK
        );
        sprig_document_free(doc);
    }
}

#[test]
fn a_document_learns_how_dense_its_screen_is() {
    let doc = page(PAGE);
    // SAFETY: `doc` is live until freed; the pointers are to locals.
    unsafe {
        let mut source = 99;
        assert_eq!(sprig_document_screen_density(doc, &mut source), 96.0);
        assert_eq!(source, SPRIG_DENSITY_UNKNOWN);
        assert_eq!(sprig_document_inches(doc, 0.5), 48.0);
        assert_eq!(
            sprig_document_set_screen_density(doc, 192.0, SPRIG_DENSITY_MEASURED),
            SPRIG_OK
        );
        assert_eq!(sprig_document_screen_density(doc, &mut source), 192.0);
        assert_eq!(source, SPRIG_DENSITY_MEASURED);
        assert_eq!(sprig_document_inches(doc, 0.5), 96.0);
        // A wrong measurement is refused and changes nothing; a wrong guess is no guess.
        assert_ne!(
            sprig_document_set_screen_density(doc, 5000.0, SPRIG_DENSITY_MEASURED),
            SPRIG_OK
        );
        assert_eq!(sprig_document_screen_density(doc, std::ptr::null_mut()), 192.0);
        assert_eq!(
            sprig_document_set_screen_density(doc, f32::NAN, SPRIG_DENSITY_GUESSED),
            SPRIG_OK
        );
        assert_eq!(sprig_document_screen_density(doc, &mut source), 96.0);
        assert_eq!(source, SPRIG_DENSITY_UNKNOWN);
        assert_ne!(sprig_document_set_screen_density(doc, 96.0, 7), SPRIG_OK);
        assert_eq!(sprig_document_set_input_distances(doc, 0.15, 0.0, -1.0), SPRIG_OK);
        sprig_document_free(doc);

        let mut edid = [0u8; 128];
        edid[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        (edid[21], edid[22]) = (60, 34);
        let mut mm = [0.0f32; 2];
        assert!(sprig_edid_size_mm(edid.as_ptr(), edid.len(), mm.as_mut_ptr()));
        assert_eq!(mm, [600.0, 340.0]);
        assert!(!sprig_edid_size_mm(edid.as_ptr(), 64, mm.as_mut_ptr()));
        assert!(!sprig_edid_size_mm(std::ptr::null(), 0, mm.as_mut_ptr()));
    }
}

#[test]
fn the_cpu_renderer_draws_the_frame() {
    let doc = page(PAGE);
    // SAFETY: `doc` is live until freed, and `image` writable.
    unsafe {
        let mut image = SprigImage {
            width: 0,
            height: 0,
            pixels: std::ptr::null_mut(),
            len: 0,
        };
        assert_eq!(sprig_document_render_cpu(doc, &mut image), SPRIG_OK);
        assert_eq!((image.width, image.height), (400, 240));
        assert_eq!(image.len, 400 * 240 * 4);
        let pixels = std::slice::from_raw_parts(image.pixels, image.len);
        // The button's green, at its middle-left (away from its label).
        let at = (40 * 400 + 30) * 4;
        assert_eq!(&pixels[at..at + 4], &[0x33, 0xaa, 0x66, 0xff]);
        sprig_image_free(&mut image);
        assert!(image.pixels.is_null() && image.len == 0);
        sprig_image_free(&mut image);
        sprig_document_free(doc);
    }
}

#[test]
fn images_load_draw_and_reach_the_image_atlas() {
    let html = r#"<html><head><style>body { margin: 0 }</style></head><body>
        <img src="file.png"><img id="m" src="mine" style="width: 8px; image-rendering: pixelated"></body></html>"#;
    let doc = page(html);
    let qoi = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../sprig-image/tests/fixtures/rgb.png"
    ))
    .unwrap();
    // A 2 by 1 image of the host's own: red, then blue.
    let mine = [255u8, 0, 0, 255, 0, 0, 255, 255];
    // SAFETY: every handle is live until freed, and every pointer readable for its length.
    unsafe {
        assert_eq!(
            sprig_document_load_image(doc, c"bad".as_ptr(), SPRIG_NUL, b"nope".as_ptr(), 4),
            SPRIG_ERROR_FORMAT
        );
        assert_eq!(
            sprig_document_set_image_rgba(doc, c"mine".as_ptr(), SPRIG_NUL, 2, 1, std::ptr::null()),
            SPRIG_ERROR_NULL
        );
        assert_eq!(
            sprig_document_load_image(doc, c"file.png".as_ptr(), SPRIG_NUL, qoi.as_ptr(), qoi.len()),
            SPRIG_OK,
            "{}",
            text(sprig_last_error())
        );
        assert_eq!(
            sprig_document_set_image_rgba(doc, c"mine".as_ptr(), SPRIG_NUL, 2, 1, mine.as_ptr()),
            SPRIG_OK
        );
        sprig_document_update(doc, 400, 240, 1.0);
        let core = sprig_core_new(8192);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        assert_eq!(sprig_core_set_image_atlas_budget(core, 512 * 512 * 4), SPRIG_OK);
        assert_eq!(sprig_core_update(core, doc), SPRIG_OK);
        let size = sprig_core_image_atlas_size(core);
        assert!((SPRIG_ATLAS_PAGE..=512).contains(&size), "{size}");
        let mut count = 0;
        let writes = array(sprig_core_image_writes(core, &mut count), count);
        assert_eq!(writes.len(), 2, "one level of each image");
        for w in &writes {
            assert_eq!(w.len, (w.width * w.height * 4) as usize);
            assert!(w.x + w.width <= size && w.y + w.height <= size);
        }
        let own = writes.iter().find(|w| (w.width, w.height) == (2, 1)).unwrap();
        assert_eq!(std::slice::from_raw_parts(own.pixels, own.len), mine);
        assert_eq!(sprig_core_image_atlas_stats(core).masks, 2);
        // The pixelated one draws red then blue, four pixels each.
        let mut image = SprigImage {
            width: 0,
            height: 0,
            pixels: std::ptr::null_mut(),
            len: 0,
        };
        assert_eq!(sprig_document_render_cpu(doc, &mut image), SPRIG_OK);
        let (_, x, y) = middle(doc, "m");
        let px = std::slice::from_raw_parts(image.pixels, image.len);
        let at = |x: f32| ((y as usize) * 400 + x as usize) * 4;
        assert_eq!(&px[at(x - 3.0)..][..4], &[255, 0, 0, 255]);
        assert_eq!(&px[at(x + 2.0)..][..4], &[0, 0, 255, 255]);
        sprig_image_free(&mut image);
        // Taken back, it's empty.
        assert_eq!(sprig_document_remove_image(doc, c"mine".as_ptr(), SPRIG_NUL), SPRIG_OK);
        sprig_document_free(doc);
        sprig_core_free(core);
    }
}

/// A file from the system's drag, as a C host gives it: by path, its name and type found from it.
fn file_item(path: &str) -> SprigDragItem {
    SprigDragItem {
        kind: SPRIG_DRAG_FILE,
        mime: std::ptr::null(),
        mime_len: 0,
        name: std::ptr::null(),
        name_len: 0,
        path: path.as_ptr().cast(),
        path_len: path.len(),
        value: std::ptr::null(),
        value_len: 0,
    }
}

/// The bytes of a string in a dropped item, which ends with a NUL byte.
fn item_text(ptr: *const std::ffi::c_char, len: usize) -> String {
    // SAFETY: Sprig wrote `len` readable bytes and a NUL at `ptr`, valid until the next call on the document.
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len + 1) };
    assert_eq!(bytes[len], 0, "ends with a NUL byte");
    String::from_utf8(bytes[..len].to_vec()).expect("UTF-8")
}

#[test]
fn files_dragged_from_the_system_drop_on_a_target_that_takes_them() {
    let doc = page(
        "<body style='margin: 0'><div id=pics dropzone='.png .jpg' style='height: 100px'></div>\
         <div id=other style='height: 100px'></div></body>",
    );
    let (pics, x, y) = middle(doc, "pics");
    let (_, ox, oy) = middle(doc, "other");
    let png = file_item("C:/art/hero.png");
    let txt = file_item("/home/me/notes.txt");
    // SAFETY: `doc` is live, the items readable for the calls, and `out` writable.
    unsafe {
        // Not what it takes.
        let r = sprig_document_drag(doc, SPRIG_DRAG_ENTER, x, y, &txt, 1);
        assert!(!r.taken);
        assert!(!sprig_document_drag(doc, SPRIG_DRAG_DROP, x, y, std::ptr::null(), 0).taken);
        assert_eq!(sprig_document_dropped_count(doc), 0);
        // What it takes, over somewhere else, then over it.
        assert!(!sprig_document_drag(doc, SPRIG_DRAG_ENTER, ox, oy, &png, 1).taken);
        assert!(sprig_document_drag(doc, SPRIG_DRAG_OVER, x, y, std::ptr::null(), 0).taken);
        let r = sprig_document_drag(doc, SPRIG_DRAG_DROP, x, y, std::ptr::null(), 0);
        assert_eq!((r.outcome, r.node), (SPRIG_OUTCOME_DROPPED, pics));
        assert_eq!(sprig_document_dropped_count(doc), 1);
        let mut out = file_item("");
        assert!(sprig_document_dropped_item(doc, 0, &mut out));
        assert_eq!(out.kind, SPRIG_DRAG_FILE);
        assert_eq!(item_text(out.name, out.name_len), "hero.png");
        assert_eq!(item_text(out.mime, out.mime_len), "image/png");
        assert_eq!(item_text(out.path, out.path_len), "C:/art/hero.png");
        assert!(!sprig_document_dropped_item(doc, 1, &mut out));
        // Bad input fails without crashing.
        let r = sprig_document_drag(doc, 9, x, y, std::ptr::null(), 0);
        assert_eq!(r.outcome, SPRIG_OUTCOME_IGNORED);
        assert!(text(sprig_last_error()).contains("drag phase"));
        let r = sprig_document_drag(doc, SPRIG_DRAG_ENTER, x, y, std::ptr::null(), 2);
        assert!(!r.taken);
        // Kept until the next update.
        sprig_document_update(doc, 400, 240, 1.0);
        assert_eq!(sprig_document_dropped_count(doc), 0);
        sprig_document_free(doc);
    }
}

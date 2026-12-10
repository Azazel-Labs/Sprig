//! ## Shaders
//!
//! The paint and effect shaders, for a backend to compile. Each is its math and its bindings:
//!
//! - The math reads records only through `sprig_*` functions (`sprig_clip(i)`, `sprig_atlas(p)`, ...) that it
//!   declares and the bindings define, and is entered through `sprig_vertex` and `sprig_fragment`
//!   (`sprig_fx_vertex`, `sprig_fx_fragment`). It comes in WGSL, and in HLSL that naga translates from the WGSL
//!   (so the two can't drift), which compiles with dxc (HLSL 2018 and 2021, DXIL and SPIR-V) and with Slang.
//! - The bindings define those functions from buffers and textures, and hold the entry points. The ones given
//!   here bind as the wgpu renderer does; an engine with its own way to fetch records (bindless, buffer addresses)
//!   writes its own and keeps the math. Compile the math and then the bindings as one source.
//! - The vertex math's position has +y up, as Direct3D, Metal and wgpu want. Vulkan's clip space has +y down:
//!   the HLSL bindings negate it when `SPRIG_CLIP_Y_DOWN` is defined; an engine's own negates it in its entry
//!   point, or flips the viewport.
//!
//! Every string here is valid for as long as the library is loaded, and NUL-terminated.

use std::sync::LazyLock;

use crate::ffi::{SprigStr, guard};

/// Paint shader sources, each with a NUL byte after it.
static SHADER: LazyLock<String> = LazyLock::new(|| format!("{}\0", sprig::render::SHADER));
static SHADER_CORE: LazyLock<String> = LazyLock::new(|| format!("{}\0", sprig::render::SHADER_CORE));
const SHADER_HLSL: &str = concat!(include_str!("../shaders/sprig_paint.hlsl"), "\0");
const SHADER_HLSL_BINDINGS: &str = concat!(include_str!("../shaders/sprig_paint_bindings.hlsl"), "\0");

/// Effect shader sources, each with a NUL byte after it.
static FX_SHADER: LazyLock<String> = LazyLock::new(|| format!("{}\0", sprig::fx::SHADER));
static FX_SHADER_CORE: LazyLock<String> = LazyLock::new(|| format!("{}\0", sprig::fx::SHADER_CORE));
const FX_SHADER_HLSL: &str = concat!(include_str!("../shaders/sprig_fx.hlsl"), "\0");
const FX_SHADER_HLSL_BINDINGS: &str = concat!(include_str!("../shaders/sprig_fx_bindings.hlsl"), "\0");

fn source(s: &'static str) -> SprigStr {
    guard(SprigStr::EMPTY, || Ok(SprigStr::of_terminated(s)))
}

/// The paint shader in WGSL, whole: its math and the wgpu renderer's bindings and entry points (`vs`, `fs`), as
/// [`records`](crate::records) describes them.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_shader_wgsl() -> SprigStr {
    source(SHADER.as_str())
}

/// The paint shader's math in WGSL, without bindings or entry points.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_shader_wgsl_core() -> SprigStr {
    source(SHADER_CORE.as_str())
}

/// The paint shader's math in HLSL (`sprig_paint.hlsl`), without bindings or entry points.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_shader_hlsl() -> SprigStr {
    source(SHADER_HLSL)
}

/// HLSL bindings for [`sprig_shader_hlsl`] (`sprig_paint_bindings.hlsl`): the records bound as the wgpu renderer
/// binds them, a register's number the binding and its space the group, and the entry points `vs` and `fs`.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_shader_hlsl_bindings() -> SprigStr {
    source(SHADER_HLSL_BINDINGS)
}

/// The effect shader in WGSL, whole, for [`SPRIG_ITEM_EFFECT`](crate::records::SPRIG_ITEM_EFFECT).
#[unsafe(no_mangle)]
pub extern "C" fn sprig_fx_shader_wgsl() -> SprigStr {
    source(FX_SHADER.as_str())
}

/// The effect shader's math in WGSL, without its binding or entry points.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_fx_shader_wgsl_core() -> SprigStr {
    source(FX_SHADER_CORE.as_str())
}

/// The effect shader's math in HLSL (`sprig_fx.hlsl`), without its binding or entry points.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_fx_shader_hlsl() -> SprigStr {
    source(FX_SHADER_HLSL)
}

/// HLSL binding for [`sprig_fx_shader_hlsl`] (`sprig_fx_bindings.hlsl`): its uniform at register b0, and the
/// entry points `vs` and `fs`.
#[unsafe(no_mangle)]
pub extern "C" fn sprig_fx_shader_hlsl_bindings() -> SprigStr {
    source(FX_SHADER_HLSL_BINDINGS)
}

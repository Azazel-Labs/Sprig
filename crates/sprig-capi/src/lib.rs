//! Sprig's C API: a page, its input and its draw data behind a C ABI, for an engine or app in C, C++ or any
//! language that calls C, drawn with its own GPU code.
//!
//! A program links this crate's static or dynamic library, includes `include/sprig.h` (generated from these
//! sources by `sprig-capi-gen`, and checked against them in CI), and makes two handles:
//!
//! - a [`SprigDocument`](document::SprigDocument): a page from HTML and CSS, brought up to date for a target's
//!   size with [`sprig_document_update`](document::sprig_document_update), which takes pointer, wheel, key and
//!   text input along the way;
//! - a [`SprigCore`](render::SprigCore): the render core, which [`sprig_core_update`](render::sprig_core_update)
//!   brings up to the document doing only the work its last update's damage needs, and which hands the program
//!   what its backend uploads and draws: byte ranges of nine buffers, rectangles of an R8 atlas, layer target
//!   sizes, passes and their items, and one shader, in WGSL ([`sprig_shader_wgsl`](shaders::sprig_shader_wgsl)) or as
//!   HLSL math that an engine binds its own way ([`shaders`]).
//!
//! ```c
//! SprigDocument *doc = sprig_document_from_html(html, SPRIG_NUL);
//! SprigCore *core = sprig_core_new(8192);
//! for (;;) {
//!     sprig_document_pointer_move(doc, mouse_x, mouse_y);
//!     sprig_document_update(doc, width, height, scale);
//!     sprig_core_update(core, doc);
//!     my_backend_draw(core); // uploads the writes, draws the passes
//! }
//! ```
//!
//! [`records`] is the backend's half of the contract, written out field by field: the records the buffers hold,
//! the shader's bindings, and the numbers it reads. The header has it all as C structs and macros, with static
//! assertions of the records' sizes on both sides. `examples/c/main.c` is a backend in plain C that draws on the
//! CPU, checked against Sprig's own CPU renderer.
//!
//! No call unwinds into C: a panic comes back as [`SPRIG_ERROR_PANIC`](ffi::SPRIG_ERROR_PANIC), and leaves the
//! handle it happened in unusable. Strings are UTF-8, passed as a pointer and a length in bytes
//! ([`SPRIG_NUL`](ffi::SPRIG_NUL) for one that ends at a NUL byte). Each handle is freed by its own function, and
//! used by one thread at a time.

#![allow(unsafe_code)]

// The header has the modules in this order, each after those it uses: keep them apart so rustfmt doesn't sort them.
pub mod ffi;

pub mod records;

pub mod document;
pub mod textures;

pub mod input;

pub mod inspector;

pub mod drag;

pub mod density;

pub mod timing;

pub mod capture;

pub mod preferences;

pub mod media;

pub mod lottie;

pub mod jobs;

pub mod tree;

pub mod classes;

pub mod controls;

pub mod domain;

pub mod events;

pub mod input_hints;

pub mod text;

pub mod window;

pub mod strings;

pub mod immediate;

pub mod immediate_spin;
pub mod immediate_widgets;

pub mod immediate_layout;

pub mod immediate_collections;

pub mod immediate_dock;

pub mod site;

pub mod markup;

#[cfg(feature = "browser")]
pub mod browser;

pub mod model;

pub mod translation;

pub mod effect_shapes;

pub mod effects;

pub mod render;

pub mod frames;

pub mod shaders;

/// The version of the C API: it changes whenever a function, a struct, a constant or the renderer's shader
/// contract changes incompatibly. Compare it with [`sprig_abi_version`](ffi::sprig_abi_version).
pub const SPRIG_ABI_VERSION: u32 = 17;

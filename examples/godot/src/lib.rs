//! Sprig in Godot 4, as a GDExtension: [`view::SprigView`], a Control that shows an HTML/CSS page drawn with
//! Godot's RenderingDevice and takes the control's input, and [`selftest::SprigSelftest`], which checks the GPU
//! frames against Sprig's CPU renderer.

use godot::prelude::*;

mod gpu;
mod input;
mod page;
mod selftest;
mod shader;
mod sync;
mod view;

struct SprigExtension;

// SAFETY: gdext requires the extension's entry point to be an `unsafe impl`: it promises Godot loads this library
// with the GDExtension interface it was built against (api-4-4 or later), which Godot checks against the
// `compatibility_minimum` in sprig.gdextension. Nothing else in this crate is unsafe.
#[gdextension]
unsafe impl ExtensionLibrary for SprigExtension {}

//! Sprig, a fast UI system for games and apps, styled with HTML and CSS conventions and built for agents to write.
//!
//! This crate is all of Sprig. A [`Document`] holds a page, its style sheets and fonts; [`Document::update`] brings
//! its [`Frame`] (computed styles, boxes and a [`DisplayList`]) up to date doing only the work a change needs, and
//! returns the [`Damage`] a renderer has to redraw. Every problem along the way is a [`Diagnostic`] with a code, a
//! source span and usually a fix.
//!
//! What draws the page is yours to choose:
//!
//! - [`render`](Document::render) draws a frame on the CPU, exactly: the reference every other renderer is checked
//!   against.
//! - [`gpu`] (feature `wgpu`) draws it with your wgpu device, into your target, with your own passes (a game view,
//!   a forward-rendered model) wherever the page has a `<canvas>`, and the page's UI drawn over them.
//! - [`render`] gives a renderer of your own (an engine's, a console's, Unreal's) the GPU renderer's draw data
//!   with no GPU API attached: buffers written as byte ranges, atlas coverage as rectangles, passes, and one
//!   shader in WGSL. Your backend owns the buffers and textures and replays the passes; [`gpu`] is that backend on
//!   wgpu.
//! - Or read the [`DisplayList`] yourself: a short list of drawing commands, patched in place, with the ranges a
//!   change touched.
//! - [`window`] (feature `window`) opens a window that shows a page and reloads it live as its files change, with
//!   the page and the GPU each on a thread of their own.
//!
//! What writes the page is yours to choose too: markup and CSS, edits from Rust ([`Document::set_text`],
//! [`Document::insert_template`] and the rest), or `im` (feature `im`), which builds it from Rust code every
//! frame, as with Dear ImGui, and changes only what changed.
//!
//! Any part runs on a thread of its own: a [`Document`] on one, a renderer on another, kept in step by the
//! [`FrameDelta`] each update records ([`Document::record_delta`]) and the renderer's [`Mirror`] applies.
//!
//! ```
//! use sprig::{Document, Viewport};
//!
//! let mut doc = Document::from_html("page.html", r#"<body><p style="color: teal">Hello</p></body>"#);
//! assert!(doc.diagnostics().is_empty());
//! let frame = doc.frame(Viewport { width: 320.0, height: 200.0, auto_height: false });
//! let image = doc.render(&frame, 1.0);
//! assert_eq!((image.width, image.height), (320, 200));
//! ```
//!
//! The modules below are the stages under the document, for what it doesn't wrap: [`dom`] (the node arena and the
//! markup parser), [`style`] (CSS and the cascade), [`layout`], [`text`] (fonts, shaping, glyph outlines) and
//! [`paint`] (display lists and the CPU renderer). [`render`] is the GPU renderer's core, under every backend.

pub use sprig_document::*;

/// The node arena, the markup parser and diagnostics.
pub use sprig_dom as dom;
/// Work split across threads: [`Jobs`] for a job system of your own, [`Pool`] to give one to a [`Document`].
pub use sprig_jobs as jobs;
/// Block, flex and grid layout over computed styles.
pub use sprig_layout as layout;
/// Display lists, what changes them, frame deltas, and the CPU renderer ([`paint::cpu`]).
pub use sprig_paint as paint;
/// The GPU renderer's core, for any GPU API: a display list's draw data (instance buffers, atlas coverage, passes)
/// and the shader that draws it, for a backend to copy and replay.
pub use sprig_render as render;
/// CSS tokens, values, selectors, style sheets and the cascade.
pub use sprig_style as style;
/// Fonts, shaping, paragraph layout and glyph outlines.
pub use sprig_text as text;

/// The GPU renderer, on wgpu (`wgpu` is re-exported here, at the version it uses): display lists drawn with
/// analytic coverage, uploaded as they change, with your own passes drawn into the page's canvases.
#[cfg(feature = "wgpu")]
pub use sprig_wgpu as gpu;

#[cfg(feature = "components")]
pub use sprig_widgets_macros::css;

/// A window that shows a page, drawn on the GPU and reloaded live when its files change.
#[cfg(feature = "window")]
pub use sprig_host as window;

/// Immediate mode: the UI built from Rust code every frame, as with Dear ImGui, as styled elements of a page.
#[cfg(feature = "im")]
pub use sprig_im as im;

/// Data binding: values in Rust that a page's text, classes and attributes follow, changed only when they do.
#[cfg(feature = "bind")]
pub use sprig_bind as bind;

/// Components: the markup and default theme of buttons, sliders, windows and the rest, shared by immediate mode,
/// builders of your own and markup written by hand.
#[cfg(feature = "components")]
pub use sprig_components as components;

/// Effects: fast vector shapes (lines, arcs, discs, rounded rectangles) with glow and additive light, lightning
/// built from them, and the [`Effect`](sprig_fx::effect::Effect)s an app registers for pages to name in CSS
/// (`effect: <name>`, see [`Document::register_effect`]).
pub use sprig_fx as fx;
/// The inspector: a page's outline, each element's box, attributes, computed style and problems, as data and as
/// a panel built with the widgets.
#[cfg(feature = "reflector")]
pub use sprig_reflector as reflector;
/// Retained widgets: a tree built once whose text, state and structure follow values in Rust, with events that
/// bubble, and the `ui!` macro that writes it.
#[cfg(feature = "widgets")]
pub use sprig_widgets as widgets;

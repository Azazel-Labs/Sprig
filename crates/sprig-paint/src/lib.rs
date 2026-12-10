//! Sprig's paint: the display list and the CPU reference renderer.
//!
//! [`build`] walks a [`LayoutResult`] in paint order and emits a flat [`DisplayList`]: rounded-rect fills
//! (solid or gradient), borders, box shadows, glyph runs, clips, opacity layers, and the slots of `canvas`
//! elements, where the host draws its own content between Sprig's. Every renderer draws the same list;
//! [`cpu::render`] is the reference the GPU renderer is checked against.
//!
//! What a page draws from outside its markup (the Lottie animations of its `lottie` elements, and the clock they
//! play by) comes in as [`Media`].

mod border_image;
mod builder;
mod clip;
pub mod cpu;
mod decor;
mod delta;
mod draw;
mod filter;
mod index;
mod list;
pub mod lottie;
mod media;
mod recolor;
mod repaint;
mod seam;
mod splice;
mod svg;
mod text;
mod transform;
pub mod vector;
mod windows;

pub use delta::{FrameDelta, Mirror};
pub use splice::{slide, splice};
pub use sprig_dom::NodeId;
pub use sprig_image;

use sprig_hash::FastMap;
use std::ops::Range;
use std::sync::Arc;

use sprig_dom::{Atom, Atoms, Tree};
pub use sprig_layout::RRect;
use sprig_layout::{BoxLayout, Held, InlineSpan, Item, LayoutResult, Rect, TextLayout};
use sprig_style::Styles;
use sprig_style::computed::{
    BorderStyle, ClipPathValue, ComputedStyle, Decoration, DecorationStyle, ImageRendering, Isolation, MaskValue,
    ObjectFit, Overflow, ScrollbarWidth, TextOverflow, UserSelect, Visibility,
};
use sprig_style::transition::{Animatable, Track};
use sprig_style::values::{
    BG_ORIGIN, BgImage, BgRepeat, BgSize, Color, Gradient, GradientKind, Length, LengthCtx, RadialSize, TransformFn,
};
use sprig_text::{FontId, Line, Paragraph, ParagraphParams, TextAlign, TextEngine};

pub use builder::*;
pub use decor::*;
pub use filter::*;
pub use index::*;
pub use list::*;
pub use media::*;
use recolor::*;
pub use repaint::*;
use text::*;
pub use transform::*;
pub use windows::*;

#[cfg(test)]
mod tests;

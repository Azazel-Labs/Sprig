//! Properties: the table of what Sprig supports, the declaration parser, and how declarations apply to a computed
//! style.
mod apply;
mod decl;
mod parse;
mod table;
mod values;
mod wide;
mod wide_values;

pub use apply::*;
pub use decl::*;
pub use parse::*;
pub use table::*;
pub(crate) use values::take_url;
use values::*;

use std::sync::Arc;

use sprig_dom::Status;

use crate::animation::{Animations, Direction, Fill};
use crate::computed::*;
use crate::token::{Tok, Token, lowercase, unescape};
use crate::transition::{Animatable, Easing, StepPosition, TransitionProperty, Transitions};
use crate::values::*;

#[cfg(test)]
mod tests;

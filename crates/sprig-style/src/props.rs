//! Properties: the table of what Sprig supports, the declaration parser, and how declarations apply to a computed
//! style.
mod apply;
mod decl;
mod parse;
mod table;
mod values;

pub use apply::*;
pub use decl::*;
pub use parse::*;
pub use table::*;
use values::*;

use std::sync::Arc;

use sprig_dom::Status;

use crate::animation::{Animations, Direction, Fill};
use crate::computed::*;
use crate::token::{Tok, Token, lowercase};
use crate::transition::{Animatable, Easing, StepPosition, TransitionProperty, Transitions};
use crate::values::*;

#[cfg(test)]
mod tests;

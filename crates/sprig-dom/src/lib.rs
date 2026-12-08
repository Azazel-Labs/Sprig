//! Sprig's document: a generational node arena, the strict HTML-shaped markup parser, and diagnostics with source
//! positions.

pub mod atom;
pub mod diag;
mod entities;
pub mod json;
pub mod markup;
pub mod tree;

pub use atom::{Atom, Atoms};
pub use diag::{Diagnostic, Severity, Source, SourceId, Sources, Span};
pub use markup::{Markup, Status, StyleBlock, StyleLink, parse};
pub use sprig_hash::{Few, Packed, SmallString};
pub use tree::{Attr, Classes, Dirty, Element, ElementState, Node, NodeId, NodeKind, Tree, USERS, UserStates};

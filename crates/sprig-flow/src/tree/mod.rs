//! The node tree's traits (see [`traits`]), its layouts and its cache.

// Submodules
mod cache;
mod layout;
mod node;
pub mod traits;

#[doc(hidden)]
#[cfg(debug_assertions)]
pub use cache::cache_mode_change_evictions;
pub use cache::{Cache, CacheSpill, ClearState};
pub use layout::{
    AxisStaticAlign, AxisStaticEdge, AxisStaticPosition, Baselines, CollapsibleMarginSet, Layout, LayoutInput,
    LayoutOutput, OofCandidate, OofCandidates, OofPositioningArea, RequestedAxis, RunMode, ScrollableOverflow,
    SizingMode,
};
pub use node::NodeId;
pub(crate) use traits::LayoutPartialTreeExt;
pub use traits::{LayoutContainingBlock, LayoutPartialTree, RoundTree, TraversePartialTree, TraverseTree};

pub use traits::LayoutFlexboxContainer;

pub use traits::LayoutGridContainer;

pub use traits::LayoutBlockContainer;

pub use layout::DetailedLayoutInfo;

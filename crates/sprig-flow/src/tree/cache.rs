//! A cache for storing the results of layout computation

use crate::RequestedAxis;
use crate::geometry::{Point, Size};
use crate::style::AvailableSpace;
use crate::tree::{
    Baselines, CollapsibleMarginSet, LayoutInput, LayoutOutput, OofCandidates, OofPositioningArea, RunMode, SizingMode,
};
use core::sync::atomic::{AtomicU16, Ordering};

/// The number of cache entries for each node in the tree
const CACHE_SIZE: usize = 9;

/// How many of a cache's measure entries are in the cache itself. The rest are in a block of the tree's
/// [`CacheSpill`], taken when a node is first measured more ways than this, which few are: most are measured once or
/// twice a pass.
const INLINE_ENTRIES: usize = 3;

/// How many measure entries a [`CacheSpill`] block holds.
const MORE_ENTRIES: usize = CACHE_SIZE - INLINE_ENTRIES;

/// A cache with no block in the spill.
const NO_BLOCK: u32 = u32::MAX;

/// A measure entry, or none.
type MeasureEntry = Option<CacheEntry<Size<f32>>>;

/// No measure entry, for array repeat expressions.
const NO_ENTRY: MeasureEntry = None;

/// `f32::INFINITY` as a u32
const INFINITY_BITS: u32 = f32::INFINITY.to_bits();
/// `f32::NEG_INFINITY` as a u32
const NEG_INFINITY_BITS: u32 = f32::NEG_INFINITY.to_bits();

// The `CacheKey` encodes two f32s as a u64. We know that the f32s will always be
// non-negative, so we pack two extra bits encoding the `RequestedAxis` into the
// sign bits of the f32s. These constants help to encode and decode those bits.

/// The sign bit of the first f32
const SIGN_BIT_1: u64 = 1u64 << 63;
/// The sign bit of the second f32
const SIGN_BIT_2: u64 = 1u64 << 31;
/// Mask of both sign bits (used to compute NON_SIGN_BITS_MASK)
const BOTH_SIGN_BITS_MASK: u64 = SIGN_BIT_1 | SIGN_BIT_2;
/// Mask of excluding the sign bits (used when setting/getting the size excluding the packed bits)
const NON_SIGN_BITS_MASK: u64 = !BOTH_SIGN_BITS_MASK;

/// Mask which includes only the bits which encode the x-axis value that we can use to ignore the
/// y-axis value when comparing a cache key.
const X_AXIS_VALUE_MASK: u64 = (u32::MAX as u64) << 32;

/// Pack `Option<f32>` into `u32`
#[inline(always)]
fn option_cache_key(input: Option<f32>) -> u32 {
    match input {
        Some(value) => value.to_bits(),
        None => INFINITY_BITS,
    }
}

/// Pack `Size<Option<f32>>` into `u64`
#[inline(always)]
fn size_option_cache_key(input: Size<Option<f32>>) -> u64 {
    (option_cache_key(input.width) as u64) << 32 | option_cache_key(input.height) as u64
}

/// Pack `AvailableSpace` into `u32`
#[inline(always)]
fn available_space_cache_key(input: AvailableSpace) -> u32 {
    match input {
        AvailableSpace::Definite(value) => (-value).to_bits(),
        AvailableSpace::MinContent => NEG_INFINITY_BITS,
        AvailableSpace::MaxContent => INFINITY_BITS,
    }
}

/// Pack `Size<AvailableSpace>` into `u64`
#[inline(always)]
#[allow(dead_code)]
fn size_available_space_cache_key(input: Size<AvailableSpace>) -> u64 {
    (available_space_cache_key(input.width) as u64) << 32 | available_space_cache_key(input.height) as u64
}

/// Encodes combination of a `known_dimension` (Option<f32>) and `AvailableSpace` in
/// a single dimension into a cache key in a single dimension.
#[inline(always)]
fn mixed_cache_key(kd: Option<f32>, avs: AvailableSpace) -> u32 {
    kd.map(|kd| kd.to_bits())
        .unwrap_or_else(|| available_space_cache_key(avs))
}

/// Encodes combination of a `known_dimension` (Option<f32>) and `AvailableSpace` in
/// two dimensions into a cache key in a single dimension.
#[inline(always)]
fn size_mixed_cache_key(kd: Size<Option<f32>>, avs: Size<AvailableSpace>) -> u64 {
    (mixed_cache_key(kd.width, avs.width) as u64) << 32 | mixed_cache_key(kd.height, avs.height) as u64
}

/// Space-optimised cache key that packs bits into as small a size as possible: aligned to 4 bytes, so a measure
/// entry (a key and a size) takes 28 bytes rather than 32.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(Rust, packed(4))]
struct CacheKey {
    /// The initial cached size of the node itself
    kd_available_space: u64,
    /// The initial cached size of the parent's node
    parent_size: u64,
    /// Whether each known dimension is definite. Normalized such that an axis
    /// without a known dimension is always `true`.
    known_dimensions_are_definite: Size<bool>,
}

impl CacheKey {
    #[inline(always)]
    #[allow(dead_code)]
    /// Return the parent size with the extra bits that encode the requested axis masked out
    fn parent_size(&self) -> u64 {
        self.parent_size & NON_SIGN_BITS_MASK
    }

    /// Return the parent size with the extra bits that encode the requested axis masked out
    /// And the y-axis value masked out
    fn x_axis_parent_size(&self) -> u64 {
        self.parent_size & (X_AXIS_VALUE_MASK & NON_SIGN_BITS_MASK)
    }

    /// Return the bits that encode the requested axis
    fn requested_axis_bits(&self) -> u64 {
        self.parent_size & BOTH_SIGN_BITS_MASK
    }

    /// Whether a cached entry with this key contains a valid size for the axis requested by `other`.
    /// Sizes computed for a single axis may contain garbage values in the other axis, so an entry
    /// is only usable if it was computed for the same axis (or for both axes).
    fn size_is_valid_for(&self, other: &CacheKey) -> bool {
        let entry_axis = self.requested_axis_bits();
        entry_axis == BOTH_SIGN_BITS_MASK || entry_axis == other.requested_axis_bits()
    }
}

impl From<&LayoutInput> for CacheKey {
    fn from(input: &LayoutInput) -> Self {
        // Pack axis enum into spare bits in the known_dimensions and available_space values
        let extra_bits = match input.axis {
            RequestedAxis::Horizontal => SIGN_BIT_1,
            RequestedAxis::Vertical => SIGN_BIT_2,
            RequestedAxis::Both => SIGN_BIT_1 | SIGN_BIT_2,
        };

        Self {
            kd_available_space: size_mixed_cache_key(input.known_dimensions, input.available_space),
            parent_size: (size_option_cache_key(input.parent_size) & NON_SIGN_BITS_MASK) | extra_bits,
            known_dimensions_are_definite: input
                .known_dimensions_are_definite
                .zip_map(input.known_dimensions, |is_definite, kd| is_definite || kd.is_none()),
        }
    }
}

/// The layout inputs that affect a node's layout but are not part of the [`CacheKey`]: the
/// [`SizingMode`] and whether each of the node's vertical margins is collapsible, packed into a `u8`.
///
/// These are determined by the layout algorithm of the node's parent and by the node's own style,
/// so they only change for a given node when one of those changes. Rather than keying every entry
/// on them, a [`Cache`] records the single mode that all of its entries were computed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CacheMode(u8);

impl CacheMode {
    /// Set if the sizing mode is `SizingMode::InherentSize`
    const INHERENT_SIZE_BIT: u8 = 0b001;
    /// Set if the node's top margin is collapsible
    const COLLAPSIBLE_START_MARGIN_BIT: u8 = 0b010;
    /// Set if the node's bottom margin is collapsible
    const COLLAPSIBLE_END_MARGIN_BIT: u8 = 0b100;

    /// The mode of a cache that has never been stored to. Which mode this is does not matter,
    /// as such a cache has no entries.
    const INITIAL: Self = Self(0);
}

impl From<&LayoutInput> for CacheMode {
    #[inline(always)]
    fn from(input: &LayoutInput) -> Self {
        let inherent_size = matches!(input.sizing_mode, SizingMode::InherentSize) as u8;
        let collapsible = input.vertical_margins_are_collapsible;
        Self(
            (inherent_size * Self::INHERENT_SIZE_BIT)
                | (collapsible.start as u8 * Self::COLLAPSIBLE_START_MARGIN_BIT)
                | (collapsible.end as u8 * Self::COLLAPSIBLE_END_MARGIN_BIT),
        )
    }
}

#[cfg(debug_assertions)]
std::thread_local! {
    /// See [`cache_mode_change_evictions`]
    static MODE_CHANGE_EVICTIONS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// The number of times that the current thread has stored a result into a non-empty [`Cache`]
/// whose entries were computed with a different `sizing_mode` or `vertical_margins_are_collapsible`,
/// dropping those entries.
///
/// This is expected when the layout algorithm of a node's parent has changed since the node was
/// last laid out. It must not happen while laying out a tree whose caches started out empty: that
/// would mean that Taffy lays a node out with more than one mode in a single pass, with each
/// change of mode throwing away the node's cache. Taffy's test suite uses this function to check
/// that. Only available in debug builds.
#[doc(hidden)]
#[cfg(debug_assertions)]
pub fn cache_mode_change_evictions() -> usize {
    MODE_CHANGE_EVICTIONS.with(|count| count.get())
}

/// Where a tree's caches keep the measure entries past the few each holds itself: one list for the whole tree, so
/// that the nodes measured many ways share its memory rather than allocating a box each. A cache takes a block the
/// first time it needs one and keeps it, emptied when it's cleared, until the spill is cleared.
///
/// Every [`Cache`] of a tree is given the same spill. Clear the spill only along with every cache that uses it, or
/// in place of them: a cache made anew with [`Cache::new`].
#[derive(Debug, Default, Clone)]
pub struct CacheSpill {
    /// The blocks caches have taken, each by one cache, which keeps its index.
    blocks: Vec<[MeasureEntry; MORE_ENTRIES]>,
}

impl CacheSpill {
    /// An empty spill.
    pub const fn new() -> Self {
        Self { blocks: Vec::new() }
    }

    /// Lets go of every block, keeping the memory.
    pub fn clear(&mut self) {
        self.blocks.clear();
    }

    /// How many blocks caches have taken.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Whether no cache has taken a block.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// Cached intermediate layout results
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CacheEntry<T> {
    /// The key for the cache entry
    key: CacheKey,
    /// The cached size and baselines of the item
    content: T,
}

/// A final layout entry: its key and the [`LayoutOutput`], with the output's options as flags, so that it takes 80
/// bytes, not 96.
#[derive(Debug, Clone, PartialEq)]
struct FinalEntry {
    /// The key for the entry
    key: CacheKey,
    /// The node's size
    size: Size<f32>,
    /// The first and last baselines, each set if its flag is
    baselines: [f32; 2],
    /// The collapsible top margin
    top_margin: CollapsibleMarginSet,
    /// The collapsible bottom margin
    bottom_margin: CollapsibleMarginSet,
    /// The out-of-flow candidates
    oof_candidates: OofCandidates,
    /// The positioning area, set if its flag is
    oof_positioning_area: OofPositioningArea,
    /// [`FinalEntry::FIRST`], [`FinalEntry::LAST`], [`FinalEntry::THROUGH`] and [`FinalEntry::AREA`]
    flags: u8,
}

impl FinalEntry {
    /// The output has a first baseline
    const FIRST: u8 = 1;
    /// The output has a last baseline
    const LAST: u8 = 2;
    /// Margins can collapse through the node
    const THROUGH: u8 = 4;
    /// The output has a positioning area
    const AREA: u8 = 8;

    /// The entry for `output`, stored under `key`
    fn new(key: CacheKey, output: LayoutOutput) -> Self {
        let flag = |set: bool, flag: u8| if set { flag } else { 0 };
        Self {
            key,
            size: output.size,
            baselines: [
                output.baselines.first.unwrap_or(0.0),
                output.baselines.last.unwrap_or(0.0),
            ],
            top_margin: output.top_margin,
            bottom_margin: output.bottom_margin,
            oof_candidates: output.oof_candidates,
            oof_positioning_area: output.oof_positioning_area.unwrap_or(OofPositioningArea {
                size: Size::ZERO,
                offset: Point::ZERO,
            }),
            flags: flag(output.baselines.first.is_some(), Self::FIRST)
                | flag(output.baselines.last.is_some(), Self::LAST)
                | flag(output.margins_can_collapse_through, Self::THROUGH)
                | flag(output.oof_positioning_area.is_some(), Self::AREA),
        }
    }

    /// The stored output
    fn output(&self) -> LayoutOutput {
        let has = |flag: u8| self.flags & flag != 0;
        LayoutOutput {
            size: self.size,
            baselines: Baselines {
                first: has(Self::FIRST).then_some(self.baselines[0]),
                last: has(Self::LAST).then_some(self.baselines[1]),
            },
            top_margin: self.top_margin,
            bottom_margin: self.bottom_margin,
            margins_can_collapse_through: has(Self::THROUGH),
            oof_candidates: self.oof_candidates.clone(),
            oof_positioning_area: has(Self::AREA).then_some(self.oof_positioning_area),
        }
    }
}

const _: () = assert!(size_of::<usize>() != 8 || size_of::<Option<FinalEntry>>() == 80 && size_of::<Cache>() == 176);

/// A cache for caching the results of a sizing a Grid Item or Flexbox Item. Its measure entries past the first few
/// are kept in the tree's [`CacheSpill`], which every call is given.
#[derive(Debug)]
pub struct Cache {
    /// The cache entry for the node's final layout
    final_layout_entry: Option<FinalEntry>,
    /// The cache entries for the node's preliminary size measurements: the first [`INLINE_ENTRIES`] here, the rest
    /// in block `more_entries` of the spill once one is stored there.
    measure_entries: [MeasureEntry; INLINE_ENTRIES],
    /// The spill's block holding the rest of the measure entries, or [`NO_BLOCK`].
    more_entries: u32,
    /// Tracks which measure entries have been used since the eviction cursor last passed them.
    /// Atomic so that [`Cache::get`] can take `&self`. Each flag is only ever written with a
    /// plain (non read-modify-write) `Relaxed` store, so a racing write can at worst lose a hint.
    recently_used_entries: AtomicU16,
    /// The next measure entry to consider replacing
    next_measure_entry: u8,
    /// Tracks if all cache entries are empty
    is_empty: bool,
    /// The `sizing_mode` and `vertical_margins_are_collapsible` inputs that all of the cache's
    /// entries were computed with. Results are only retrieved for inputs that have the same mode,
    /// and storing a result that was computed with a different mode drops the existing entries.
    mode: CacheMode,
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        Self {
            final_layout_entry: self.final_layout_entry.clone(),
            measure_entries: self.measure_entries.clone(),
            more_entries: self.more_entries,
            recently_used_entries: AtomicU16::new(self.recently_used_entries.load(Ordering::Relaxed)),
            next_measure_entry: self.next_measure_entry,
            is_empty: self.is_empty,
            mode: self.mode,
        }
    }
}

/// Equal when they hold the same entries in the cache itself and the same spill block, if any.
impl PartialEq for Cache {
    fn eq(&self, other: &Self) -> bool {
        self.final_layout_entry == other.final_layout_entry
            && self.measure_entries == other.measure_entries
            && self.more_entries == other.more_entries
            && self.recently_used_entries.load(Ordering::Relaxed) == other.recently_used_entries.load(Ordering::Relaxed)
            && self.next_measure_entry == other.next_measure_entry
            && self.is_empty == other.is_empty
            && self.mode == other.mode
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

impl Cache {
    /// Create a new empty cache
    pub const fn new() -> Self {
        Self {
            final_layout_entry: None,
            measure_entries: [NO_ENTRY; INLINE_ENTRIES],
            more_entries: NO_BLOCK,
            recently_used_entries: AtomicU16::new(0),
            next_measure_entry: 0,
            is_empty: true,
            mode: CacheMode::INITIAL,
        }
    }

    /// Try to retrieve a cached result from the cache
    #[inline]
    pub fn get(&self, spill: &CacheSpill, input: &LayoutInput) -> Option<LayoutOutput> {
        if self.mode != CacheMode::from(input) {
            return None;
        }
        let key = CacheKey::from(input);
        match input.run_mode {
            RunMode::PerformLayout => self
                .final_layout_entry
                .as_ref()
                .filter(|entry| entry.key == key)
                .map(FinalEntry::output),
            RunMode::ComputeSize => {
                for (index, entry) in self.entries(spill).enumerate() {
                    let Some(entry) = entry else { continue };
                    if entry.key.kd_available_space == key.kd_available_space
                        && entry.key.known_dimensions_are_definite == key.known_dimensions_are_definite
                        && (entry.key.x_axis_parent_size() == key.x_axis_parent_size())
                        && entry.key.size_is_valid_for(&key)
                    {
                        let used = self.recently_used_entries.load(Ordering::Relaxed);
                        self.recently_used_entries.store(used | 1 << index, Ordering::Relaxed);
                        return Some(LayoutOutput::from_outer_size(entry.content));
                    }
                }

                None
            }
            RunMode::PerformHiddenLayout => None,
        }
    }

    /// Store a computed size in the cache
    pub fn store(&mut self, spill: &mut CacheSpill, input: &LayoutInput, layout_output: LayoutOutput) {
        if input.run_mode == RunMode::PerformHiddenLayout {
            return;
        }
        let mode = CacheMode::from(input);
        if self.mode != mode {
            #[cfg(debug_assertions)]
            if !self.is_empty {
                MODE_CHANGE_EVICTIONS.with(|count| count.set(count.get() + 1));
            }
            self.clear(spill);
            self.mode = mode;
        }
        let key = CacheKey::from(input);
        match input.run_mode {
            RunMode::PerformLayout => {
                self.is_empty = false;
                self.final_layout_entry = Some(FinalEntry::new(key, layout_output))
            }
            RunMode::ComputeSize => {
                // Measure entries only store the size, and cache hits are reconstructed with
                // `LayoutOutput::from_outer_size`, which resets the margin-collapse metadata
                // (`top_margin`, `bottom_margin`, `margins_can_collapse_through`). Results that
                // carry such metadata cannot be reconstructed from their size, so don't cache them.
                if layout_output.margins_can_collapse_through
                    || layout_output.top_margin != CollapsibleMarginSet::ZERO
                    || layout_output.bottom_margin != CollapsibleMarginSet::ZERO
                {
                    return;
                }
                self.is_empty = false;
                let stored = self
                    .entries(spill)
                    .position(|entry| entry.as_ref().is_some_and(|entry| entry.key == key));
                if let Some(index) = stored {
                    self.entry_mut(spill, index).as_mut().unwrap().content = layout_output.size;
                    *self.recently_used_entries.get_mut() |= 1 << index;
                    return;
                }
                while *self.recently_used_entries.get_mut() & (1 << self.next_measure_entry) != 0 {
                    *self.recently_used_entries.get_mut() &= !(1 << self.next_measure_entry);
                    self.next_measure_entry += 1;
                    if self.next_measure_entry == CACHE_SIZE as u8 {
                        self.next_measure_entry = 0;
                    }
                }
                let entry_index = self.next_measure_entry as usize;
                *self.entry_mut(spill, entry_index) = Some(CacheEntry {
                    key,
                    content: layout_output.size,
                });
                *self.recently_used_entries.get_mut() |= 1 << entry_index;
                self.next_measure_entry += 1;
                if self.next_measure_entry == CACHE_SIZE as u8 {
                    self.next_measure_entry = 0;
                }
            }
            RunMode::PerformHiddenLayout => {}
        }
    }

    /// Clear all cache entries and reports clear operation outcome ([`ClearState`])
    pub fn clear(&mut self, spill: &mut CacheSpill) -> ClearState {
        if self.is_empty {
            return ClearState::AlreadyEmpty;
        }
        self.is_empty = true;
        self.final_layout_entry = None;
        self.measure_entries = [NO_ENTRY; INLINE_ENTRIES];
        // The block is kept, emptied, for the next time the node is measured that many ways.
        if let Some(more) = spill.blocks.get_mut(self.more_entries as usize) {
            *more = [NO_ENTRY; MORE_ENTRIES];
        }
        *self.recently_used_entries.get_mut() = 0;
        self.next_measure_entry = 0;
        ClearState::Cleared
    }

    /// Returns true if all cache entries are None, else false
    pub fn is_empty(&self, spill: &CacheSpill) -> bool {
        self.final_layout_entry.is_none() && !self.entries(spill).any(|entry| entry.is_some())
    }

    /// The measure entries, in order: those in the cache, then those in its spill block, if it has one.
    fn entries<'a>(&'a self, spill: &'a CacheSpill) -> impl Iterator<Item = &'a MeasureEntry> {
        self.measure_entries
            .iter()
            .chain(spill.blocks.get(self.more_entries as usize).into_iter().flatten())
    }

    /// Measure entry `index`, to store to, taking a spill block for it if it's past those in the cache.
    fn entry_mut<'a>(&'a mut self, spill: &'a mut CacheSpill, index: usize) -> &'a mut MeasureEntry {
        let Some(k) = index.checked_sub(INLINE_ENTRIES) else {
            return &mut self.measure_entries[index];
        };
        if self.more_entries == NO_BLOCK {
            self.more_entries = spill.blocks.len() as u32;
            spill.blocks.push([NO_ENTRY; MORE_ENTRIES]);
        }
        &mut spill.blocks[self.more_entries as usize][k]
    }
}

/// Clear operation outcome. See [`Cache::clear`]
pub enum ClearState {
    /// Cleared some values
    Cleared,
    /// Everything was already cleared
    AlreadyEmpty,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Line;
    use crate::tree::SizingMode;

    fn input(width: f32) -> LayoutInput {
        LayoutInput {
            run_mode: RunMode::ComputeSize,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: Size {
                width: Some(width),
                height: None,
            },
            known_dimensions_are_definite: Size {
                width: true,
                height: true,
            },
            parent_size: Size::NONE,
            available_space: Size {
                width: AvailableSpace::MaxContent,
                height: AvailableSpace::MaxContent,
            },
            vertical_margins_are_collapsible: Line::FALSE,
        }
    }

    fn output(width: f32) -> LayoutOutput {
        LayoutOutput::from_outer_size(Size { width, height: width })
    }

    #[test]
    fn final_layouts_come_back_as_stored() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        let layout = LayoutInput {
            run_mode: RunMode::PerformLayout,
            ..input(5.0)
        };
        let area = OofPositioningArea {
            size: Size {
                width: 3.0,
                height: 4.0,
            },
            offset: Point { x: -1.0, y: 2.0 },
        };
        let outputs = [
            output(5.0),
            LayoutOutput {
                baselines: Baselines {
                    first: Some(0.0),
                    last: None,
                },
                margins_can_collapse_through: true,
                oof_positioning_area: Some(area),
                ..output(5.0)
            },
            LayoutOutput {
                baselines: Baselines {
                    first: None,
                    last: Some(-2.5),
                },
                top_margin: CollapsibleMarginSet::from_margin(3.0),
                bottom_margin: CollapsibleMarginSet::from_margin(-1.0),
                ..output(5.0)
            },
        ];
        for stored in outputs {
            cache.store(&mut spill, &layout, stored.clone());
            assert_eq!(cache.get(&spill, &layout), Some(stored));
        }
        assert_eq!(
            cache.get(&spill, &input(5.0)),
            None,
            "a measure isn't answered by the final layout"
        );
    }

    #[test]
    fn recently_used_measure_entries_get_a_second_chance() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        for width in 0..CACHE_SIZE {
            cache.store(&mut spill, &input(width as f32), output(width as f32));
        }
        cache.store(&mut spill, &input(CACHE_SIZE as f32), output(CACHE_SIZE as f32));

        assert_eq!(cache.get(&spill, &input(1.0)), Some(output(1.0)));
        cache.store(
            &mut spill,
            &input((CACHE_SIZE + 1) as f32),
            output((CACHE_SIZE + 1) as f32),
        );

        assert_eq!(cache.get(&spill, &input(1.0)), Some(output(1.0)));
        assert_eq!(cache.get(&spill, &input(2.0)), None);
    }

    #[test]
    fn measurements_past_those_in_the_cache_go_in_a_spill_block_kept_when_cleared() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        let mut other = Cache::new();
        for width in 0..INLINE_ENTRIES {
            cache.store(&mut spill, &input(width as f32), output(width as f32));
        }
        assert!(spill.is_empty());
        cache.store(&mut spill, &input(10.0), output(10.0));
        assert_eq!(spill.len(), 1);
        for width in 0..INLINE_ENTRIES {
            assert_eq!(cache.get(&spill, &input(width as f32)), Some(output(width as f32)));
        }
        assert_eq!(cache.get(&spill, &input(10.0)), Some(output(10.0)));

        // Another cache in the same spill takes a block of its own, and neither sees the other's entries.
        for width in 20..20 + CACHE_SIZE {
            other.store(&mut spill, &input(width as f32), output(width as f32));
        }
        assert_eq!(spill.len(), 2);
        assert_eq!(cache.get(&spill, &input(25.0)), None);
        assert_eq!(other.get(&spill, &input(10.0)), None);
        assert_eq!(other.get(&spill, &input(25.0)), Some(output(25.0)));

        cache.clear(&mut spill);
        assert!(cache.is_empty(&spill) && cache.get(&spill, &input(10.0)).is_none());
        assert_eq!(
            other.get(&spill, &input(25.0)),
            Some(output(25.0)),
            "the other's block is untouched"
        );
        cache.store(&mut spill, &input(1.0), output(1.0));
        cache.store(&mut spill, &input(2.0), output(2.0));
        cache.store(&mut spill, &input(3.0), output(3.0));
        cache.store(&mut spill, &input(4.0), output(4.0));
        assert_eq!(spill.len(), 2, "a cleared cache fills its block again");
        assert_eq!(cache.get(&spill, &input(4.0)), Some(output(4.0)));
    }

    #[test]
    fn storing_an_existing_measurement_updates_it_in_place() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        cache.store(&mut spill, &input(1.0), output(1.0));
        cache.store(&mut spill, &input(2.0), output(2.0));
        cache.store(&mut spill, &input(1.0), output(3.0));

        assert_eq!(cache.entries(&spill).flatten().count(), 2);
        assert_eq!(cache.get(&spill, &input(1.0)), Some(output(3.0)));
    }

    #[test]
    fn measurements_with_margin_collapse_metadata_are_not_cached() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();

        let mut collapse_through = output(1.0);
        collapse_through.margins_can_collapse_through = true;
        cache.store(&mut spill, &input(1.0), collapse_through);
        assert_eq!(cache.get(&spill, &input(1.0)), None);

        let mut carried_margin = output(2.0);
        carried_margin.top_margin = CollapsibleMarginSet::from_margin(10.0);
        cache.store(&mut spill, &input(2.0), carried_margin);
        assert_eq!(cache.get(&spill, &input(2.0)), None);
    }

    #[test]
    fn retrieving_a_measurement_only_marks_its_slot_as_used() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        cache.store(&mut spill, &input(1.0), output(1.0));
        cache.store(&mut spill, &input(2.0), output(2.0));
        cache.recently_used_entries = AtomicU16::new(0);
        let entries = cache.measure_entries.clone();

        assert_eq!(cache.get(&spill, &input(1.0)), Some(output(1.0)));
        assert_eq!(cache.measure_entries, entries);
        assert!(spill.is_empty(), "two measurements fit in the cache");
        assert_ne!(cache.recently_used_entries.load(Ordering::Relaxed), 0);
    }

    fn perform_layout_input(width: f32, height: f32) -> LayoutInput {
        LayoutInput {
            run_mode: RunMode::PerformLayout,
            known_dimensions: Size {
                width: Some(width),
                height: Some(height),
            },
            parent_size: Size {
                width: Some(width),
                height: Some(height),
            },
            ..input(width)
        }
    }

    /// Inputs that differ from `input`/`perform_layout_input` only in their mode
    fn other_modes(input: LayoutInput) -> [LayoutInput; 4] {
        [
            LayoutInput {
                sizing_mode: SizingMode::ContentSize,
                ..input
            },
            LayoutInput {
                vertical_margins_are_collapsible: Line::TRUE,
                ..input
            },
            LayoutInput {
                vertical_margins_are_collapsible: Line {
                    start: true,
                    end: false,
                },
                ..input
            },
            LayoutInput {
                vertical_margins_are_collapsible: Line {
                    start: false,
                    end: true,
                },
                ..input
            },
        ]
    }

    #[test]
    fn cache_mode_distinguishes_every_combination_of_inputs() {
        let mut modes = [CacheMode::INITIAL; 8];
        for (index, mode) in modes.iter_mut().enumerate() {
            *mode = CacheMode::from(&LayoutInput {
                sizing_mode: if index & 1 == 0 {
                    SizingMode::ContentSize
                } else {
                    SizingMode::InherentSize
                },
                vertical_margins_are_collapsible: Line {
                    start: index & 2 != 0,
                    end: index & 4 != 0,
                },
                ..input(1.0)
            });
        }
        for (index, mode) in modes.iter().enumerate() {
            assert!(!modes[..index].contains(mode));
        }
    }

    #[test]
    fn retrieving_with_a_different_mode_misses_and_keeps_the_entries() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        cache.store(&mut spill, &perform_layout_input(100.0, 50.0), output(1.0));
        cache.store(&mut spill, &input(1.0), output(2.0));

        for other in other_modes(perform_layout_input(100.0, 50.0)) {
            assert_eq!(cache.get(&spill, &other), None);
        }
        for other in other_modes(input(1.0)) {
            assert_eq!(cache.get(&spill, &other), None);
        }

        assert_eq!(cache.get(&spill, &perform_layout_input(100.0, 50.0)), Some(output(1.0)));
        assert_eq!(cache.get(&spill, &input(1.0)), Some(output(2.0)));
    }

    #[test]
    fn storing_with_a_different_mode_drops_the_existing_entries() {
        for other in other_modes(input(3.0)) {
            let mut cache = Cache::new();
            let mut spill = CacheSpill::new();
            cache.store(&mut spill, &perform_layout_input(100.0, 50.0), output(1.0));
            cache.store(&mut spill, &input(1.0), output(2.0));

            cache.store(&mut spill, &other, output(3.0));
            assert_eq!(cache.get(&spill, &other), Some(output(3.0)));
            assert!(cache.final_layout_entry.is_none());
            assert_eq!(cache.entries(&spill).flatten().count(), 1);

            // The old entries are gone, even for inputs that have the mode that the cache had before
            cache.store(&mut spill, &input(4.0), output(4.0));
            assert_eq!(cache.get(&spill, &perform_layout_input(100.0, 50.0)), None);
            assert_eq!(cache.get(&spill, &input(1.0)), None);
            assert_eq!(cache.get(&spill, &other), None);
            assert_eq!(cache.get(&spill, &input(4.0)), Some(output(4.0)));
        }

        for other in other_modes(perform_layout_input(100.0, 50.0)) {
            let mut cache = Cache::new();
            let mut spill = CacheSpill::new();
            cache.store(&mut spill, &perform_layout_input(100.0, 50.0), output(1.0));
            cache.store(&mut spill, &input(1.0), output(2.0));

            cache.store(&mut spill, &other, output(3.0));
            assert_eq!(cache.get(&spill, &other), Some(output(3.0)));
            assert!(cache.entries(&spill).all(|entry| entry.is_none()));
            assert_eq!(cache.get(&spill, &perform_layout_input(100.0, 50.0)), None);
        }
    }

    #[test]
    fn hidden_layouts_do_not_affect_the_cache() {
        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        cache.store(&mut spill, &input(1.0), output(1.0));
        cache.store(&mut spill, &LayoutInput::HIDDEN, output(2.0));
        assert_eq!(cache.get(&spill, &input(1.0)), Some(output(1.0)));
    }

    #[test]
    #[cfg(debug_assertions)]
    fn mode_change_evictions_are_counted_for_non_empty_caches_only() {
        let content_size = LayoutInput {
            sizing_mode: SizingMode::ContentSize,
            ..input(1.0)
        };
        let evictions = cache_mode_change_evictions();

        let mut cache = Cache::new();
        let mut spill = CacheSpill::new();
        cache.store(&mut spill, &content_size, output(1.0));
        cache.store(
            &mut spill,
            &LayoutInput {
                sizing_mode: SizingMode::ContentSize,
                ..input(2.0)
            },
            output(2.0),
        );
        assert_eq!(cache_mode_change_evictions(), evictions);

        cache.store(&mut spill, &input(1.0), output(1.0));
        assert_eq!(cache_mode_change_evictions(), evictions + 1);

        cache.clear(&mut spill);
        cache.store(&mut spill, &content_size, output(1.0));
        assert_eq!(cache_mode_change_evictions(), evictions + 1);
    }
}

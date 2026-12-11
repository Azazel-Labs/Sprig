//! The cascade: which declarations apply to each element, in which order, and the computed styles they make.
mod cascader;
mod resolve;

use cascader::*;
pub(crate) use resolve::*;

use sprig_hash::{FastHasher, FastMap, FastSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use sprig_dom::{Atom, Atoms, Diagnostic, NodeId, NodeKind, SourceId, Tree};

use crate::computed::{ComputedStyle, Content, DecorationLines, Display, Float, Generated, affects_layout};
use crate::props::{self, Decl};
use crate::selector::{MatchAtoms, PseudoElement, Selector, SubjectKey, matches};
use crate::sheet::{Declaration, InlineScratch, Origin, StyleSheet, decl_error, parse_inline_into};
use crate::token::{Tok, tokenize};
use crate::values::Root;

/// A matched rule's index keeps the [`PseudoElement`] its selector styles above this bit.
const KIND_SHIFT: u32 = 30;
const RULE_BITS: u32 = (1 << KIND_SHIFT) - 1;

/// Where a rule's selector is, plus what orders it.
#[derive(Clone, Copy, Debug)]
struct Entry {
    sheet: u32,
    rule: u32,
    selector: u32,
    /// (origin, specificity, source order), compared as a tuple.
    key: (u8, u32, u32),
}

/// The rules of a document's sheets, bucketed by their subject's most selective part, so an element tests only the
/// rules that could match it.
#[derive(Clone, Debug, Default)]
pub struct RuleIndex {
    by_id: FastMap<Atom, Vec<Entry>>,
    by_class: FastMap<Atom, Vec<Entry>>,
    by_tag: FastMap<Atom, Vec<Entry>>,
    universal: Vec<Entry>,
    /// What selectors test in compounds other than their subject (`.dark p` tests `dark` there): a change to
    /// one of these on an element can change its descendants' styles.
    ancestor_classes: FastSet<Atom>,
    ancestor_ids: FastSet<Atom>,
    ancestor_attrs: FastSet<Atom>,
    ancestor_states: bool,
    /// Whether any selector tests where an element is among its siblings (`:first-child` and the like), and
    /// whether one tests it of an element's ancestor (`li:nth-child(odd) span`) rather than of the element.
    positional: bool,
    positional_ancestors: bool,
}

/// Something about an element that changed, for [`RuleIndex::affects_descendants`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Class(Atom),
    Id(Atom),
    Attr(Atom),
    /// Hover, active or focus.
    State,
}

impl RuleIndex {
    pub fn new(sheets: &[StyleSheet]) -> RuleIndex {
        let mut index = RuleIndex::default();
        let mut order = 0u32;
        let mut keys = Vec::new();
        for (si, sheet) in sheets.iter().enumerate() {
            let origin = match sheet.origin {
                Origin::UserAgent => 0,
                Origin::Author => 1,
            };
            for (ri, rule) in sheet.rules.iter().enumerate() {
                order += 1;
                for (xi, sel) in rule.selectors.iter().enumerate() {
                    let e = Entry {
                        sheet: si as u32,
                        rule: ri as u32,
                        selector: xi as u32,
                        key: (origin, sel.specificity, order),
                    };
                    for (compound, _) in sel.parts.iter().skip(1) {
                        compound.visit(&mut |c| {
                            index.ancestor_classes.extend(c.classes.iter().copied());
                            index.ancestor_ids.extend(c.id);
                            index.ancestor_attrs.extend(c.attrs.iter().map(|a| a.name));
                            index.ancestor_states |= c.pseudos.iter().any(|p| p.is_state());
                            index.positional_ancestors |= c.pseudos.iter().any(|p| p.is_structural());
                        });
                    }
                    for (c, _) in &sel.parts {
                        c.visit(&mut |c| index.positional |= c.pseudos.iter().any(|p| p.is_structural()));
                    }
                    let s = sel.subject();
                    keys.clear();
                    if !s.candidate_keys(&mut keys) {
                        index.universal.push(e);
                    } else {
                        for key in &keys {
                            match *key {
                                SubjectKey::Id(id) => index.by_id.entry(id).or_default().push(e),
                                SubjectKey::Class(c) => index.by_class.entry(c).or_default().push(e),
                                SubjectKey::Tag(t) => index.by_tag.entry(t).or_default().push(e),
                            }
                        }
                    }
                }
            }
        }
        index
    }

    /// Whether a change to `feature` on an element can change its descendants' styles through selectors (as
    /// opposed to through inheritance, which [`restyle`] follows anyway).
    pub fn affects_descendants(&self, feature: Feature) -> bool {
        match feature {
            Feature::Class(c) => self.ancestor_classes.contains(&c),
            Feature::Id(i) => self.ancestor_ids.contains(&i),
            Feature::Attr(a) => self.ancestor_attrs.contains(&a),
            Feature::State => self.ancestor_states,
        }
    }

    /// Whether any selector tests where an element is among its siblings, so that adding or removing a child
    /// can change its siblings' styles.
    pub fn positional(&self) -> bool {
        self.positional
    }

    /// Whether a selector tests where an ancestor of the element it styles is among its siblings, so that adding
    /// or removing a child can change styles all through its siblings' subtrees, not only theirs.
    pub fn positional_ancestors(&self) -> bool {
        self.positional_ancestors
    }
}

/// The computed styles of a document's elements, indexed by node slot.
#[derive(Clone, Debug, Default)]
pub struct Styles {
    /// Each node slot's style in `slab`, or [`NO_STYLE`].
    by_slot: Vec<u32>,
    /// The styles elements hold: elements that share one hold the same. An entry nothing holds (`refs` 0, in
    /// `free`) keeps its old style until a new one is moved in.
    slab: Vec<ComputedStyle>,
    /// How many hold each style in `slab`: elements, and what a restyle keeps to share or compare. Counted
    /// plainly: a restyle of thousands of elements takes and lets go of a style for each.
    refs: Vec<u32>,
    free: Vec<u32>,
    /// The style the outermost elements inherit from, made once.
    document: Option<StyleId>,
    /// The root element's font size and line height, which `rem` and `rlh` are of.
    pub root: Root,
    /// Whether any computed value depends on the viewport's size (a font size or line height in `vw` or `vh`),
    /// so a resize must restyle.
    pub viewport_dependent: bool,
    /// What restyles changed of elements that have transitions (before or after): each element and its
    /// animatable values before, for the caller to start transitions from. Restyles add to it; the caller takes
    /// them.
    pub transition_from: Vec<(NodeId, crate::transition::AnimatedValues)>,
    /// Replaced elements' natural sizes in CSS pixels (an `img`'s image), set by whoever loads what they show:
    /// layout sizes them by these where CSS and their attributes leave it to them.
    pub natural_sizes: FastMap<NodeId, (f32, f32)>,
    /// The elements styled with `::before` or `::after` boxes ([`ComputedStyle::generated`]) since the caller
    /// last took them: what makes the boxes takes them and gives each its style with [`Styles::set_own`].
    pub generated: Vec<NodeId>,
    /// Diagnostics already reported, so restyling doesn't report them again.
    seen: FastSet<(SourceId, u32, &'static str)>,
    /// What a restyle keeps for the next.
    scratch: Scratch,
}

/// What restyling keeps from one restyle to the next, so a steady one allocates next to nothing: its lists, and
/// the work of resolving `var()`s, which elements share across restyles as well as within one.
#[derive(Clone, Debug, Default)]
struct Scratch {
    candidates: Vec<Entry>,
    matched: Vec<(u32, u32)>,
    /// Each element's matched rules as of its last match, by node slot: the element, and the set's index in
    /// `matched_sets`. An element restyled only because its parent's style changed matches as it did, and
    /// reuses them.
    matched_of: Vec<Option<Matched>>,
    /// The different sets of matched rules elements have had, each once, and the index of each.
    matched_sets: Vec<Box<[(u32, u32)]>>,
    matched_ids: FastMap<Box<[(u32, u32)]>, u32>,
    resolved: Vec<Decl>,
    /// An element's inline declarations, and the lists parsing them reuses.
    inline: Vec<Declaration>,
    inline_scratch: InlineScratch,
    /// Elements to style: each with whether its subtree is styled whatever its style does, and whether it's
    /// matched again (or reuses its matched rules).
    stack: Vec<(NodeId, bool, bool)>,
    roots: Vec<RestyleRoot>,
    svg_tags: Vec<Atom>,
    presentation: Vec<(Atom, &'static str)>,
    /// See [`Work`].
    vars: FastMap<VarKey, Resolved>,
    /// Every set of custom properties an element has had, so an element that's back to a set it had (a theme
    /// toggled back) shares it, and its `var()`s are already resolved for it.
    customs: FastSet<CustomProperties>,
    custom: Vec<(Arc<str>, Arc<str>)>,
    /// Styles made in this run, to share with the elements that would make the same one, in sets of
    /// [`SHARED_WAYS`] by hash.
    shared: Vec<Shared>,
    /// Counts lookups in `shared`, to tell which style in a set was used longest ago.
    shared_clock: u64,
    /// The last few changes from one held style to a shared one (see [`Cascader::diff`]).
    diffed: Vec<Diffed>,
    /// The entry in `diffed` to replace next.
    diffed_next: usize,
    /// Makes every style anew, for the tests to compare sharing with.
    no_share: bool,
    /// The style [`Cascader::styled`] last made, until it's stored: kept here rather than returned, so the
    /// many elements that share a style never move one around (see [`Styled`]).
    fresh: Option<ComputedStyle>,
    /// How many styles were made, not shared, for the tests.
    #[cfg(test)]
    made: usize,
}

/// A style an element made from its parent's and the rules it matched: another element with the same parent
/// style matching the same rules makes the same style, so it takes this one instead. The parent's style is held,
/// so its id, in the key, can't be another's while this lasts.
#[derive(Clone, Debug, Default)]
struct Shared {
    hash: u64,
    parent: Option<StyleId>,
    root: (u32, u32),
    /// The matched rules' set in `Scratch::matched_sets`, or [`NO_SET`] for rules kept in `matched` instead.
    set: u32,
    matched: Vec<(u32, u32)>,
    /// The `style` attribute of the element the style was made for, empty without one: elements with the same
    /// inline declarations share a style too.
    inline: String,
    style: Option<StyleId>,
    viewport_dependent: bool,
    /// When it was last made or shared (see `Scratch::shared_clock`).
    used: u64,
}

/// What an element matched as of its last match (see `Scratch::matched_of`).
#[derive(Clone, Copy, Debug)]
struct Matched {
    node: NodeId,
    /// Its set's index in `Scratch::matched_sets`.
    set: u32,
    /// Whether it has declarations of its own: a `style` attribute, or an svg element's presentation attributes.
    /// Either changing restyles it as changed itself, so it's matched again.
    own: bool,
}

/// How many different sets of matched rules a document's styles keep (see `Scratch::matched_of`).
const MATCHED_SETS: usize = 4096;

/// No set of matched rules: more than [`MATCHED_SETS`] were kept.
const NO_SET: u32 = u32::MAX;

/// How many styles a run keeps to share, by the hash of what made them.
const SHARED_SLOTS: usize = 64;

/// A change from an element's old style to a shared one: whether they're the same, and if not, whether the
/// change affects layout. Both styles are held, so their ids can't be others' while this lasts.
#[derive(Clone, Debug)]
struct Diffed {
    old: StyleId,
    new: StyleId,
    same: bool,
    layout: bool,
    recolor: bool,
}

/// How many such changes a run remembers.
const DIFFED: usize = 8;

/// How many of them a hash may be in: the styles elements alternate between (a card's label, then its button)
/// can share a hash's set without pushing each other out.
const SHARED_WAYS: usize = 4;

/// What [`Cascader::style_of`] made: a new style, in `Scratch::fresh` (and the shared slot it fills, if any), or
/// one an element made before to share. Small, so returning it costs nothing: with the style in it, returning it
/// copied the whole style for every element, shared or not, wherever the compiler didn't inline the return away.
#[derive(Clone, Copy)]
enum Styled {
    Fresh(Option<usize>),
    Shared(StyleId),
}

/// A style in [`Styles`]' slab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StyleId(u32);

/// A node slot without a style.
const NO_STYLE: u32 = u32::MAX;

/// How many resolved `var()`s, or sets of custom properties, [`Scratch`] keeps before starting over.
const SCRATCH_VARS: usize = 4096;
const SCRATCH_CUSTOMS: usize = 1024;

impl Styles {
    /// The style of an element; `None` for text, the document, stale ids and anything inside `display: none`.
    #[inline]
    pub fn get(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.id(node).map(|id| self.style(id))
    }

    #[inline]
    fn id(&self, node: NodeId) -> Option<StyleId> {
        let &i = self.by_slot.get(node.index())?;
        (i != NO_STYLE).then_some(StyleId(i))
    }

    #[inline]
    fn style(&self, id: StyleId) -> &ComputedStyle {
        &self.slab[id.0 as usize]
    }

    /// Holds `id` once more.
    fn retain(&mut self, id: StyleId) -> StyleId {
        self.refs[id.0 as usize] += 1;
        id
    }

    /// Lets go of `id` once: held no more, its entry is filled again.
    fn release(&mut self, id: StyleId) {
        let r = &mut self.refs[id.0 as usize];
        *r -= 1;
        if *r == 0 {
            self.free.push(id.0);
        }
    }

    /// Stores `style`, held once.
    fn add(&mut self, style: ComputedStyle) -> StyleId {
        match self.free.pop() {
            Some(i) => {
                self.slab[i as usize] = style;
                self.refs[i as usize] = 1;
                StyleId(i)
            }
            None => {
                self.slab.push(style);
                self.refs.push(1);
                StyleId(self.slab.len() as u32 - 1)
            }
        }
    }

    /// Stores `style` as an element's new style: in `old`, its old one, when nothing else holds that, so a restyle
    /// allocates nothing once there are styles to fill.
    fn replace(&mut self, old: Option<StyleId>, style: ComputedStyle) -> StyleId {
        match old {
            Some(id) if self.refs[id.0 as usize] == 1 => {
                self.slab[id.0 as usize] = style;
                id
            }
            Some(id) => {
                self.release(id);
                self.add(style)
            }
            None => self.add(style),
        }
    }

    /// Lets go of the style of node slot `node`, whose node was removed, so the slot has none when it's used
    /// again.
    pub fn forget(&mut self, node: NodeId) {
        if let Some(old) = self.take(node) {
            self.release(old);
        }
    }

    /// Gives node `node` (a generated box, which the cascade doesn't style) `style`. Returns whether it's
    /// different from the style it had, and if so whether the change [`affects_layout`] and whether it's only of
    /// colors, as a [`StyleChange`] tells.
    pub fn set_own(&mut self, node: NodeId, style: &ComputedStyle) -> (bool, bool, bool) {
        let old = self.id(node);
        if let Some(o) = old {
            let o = self.style(o);
            if o == style {
                return (false, false, false);
            }
            let layout = affects_layout(o, style);
            let recolor = !layout && crate::only_colors_differ(o, style);
            let id = self.replace(old, style.clone());
            self.set(node, Some(id));
            return (true, layout, recolor);
        }
        let id = self.add(style.clone());
        self.set(node, Some(id));
        (true, true, false)
    }

    fn take(&mut self, node: NodeId) -> Option<StyleId> {
        let slot = self.by_slot.get_mut(node.index())?;
        let i = std::mem::replace(slot, NO_STYLE);
        (i != NO_STYLE).then_some(StyleId(i))
    }

    fn set(&mut self, node: NodeId, style: Option<StyleId>) {
        let i = node.index();
        if i >= self.by_slot.len() {
            self.by_slot.resize(i + 1, NO_STYLE);
        }
        self.by_slot[i] = style.map_or(NO_STYLE, |s| s.0);
    }

    /// The style the outermost elements inherit from.
    fn document(&mut self) -> StyleId {
        match self.document {
            Some(d) => d,
            None => {
                let d = self.add(ComputedStyle::initial());
                self.document = Some(d);
                d
            }
        }
    }
}

/// Everything the cascade reads.
pub struct CascadeInput<'a> {
    pub tree: &'a Tree,
    pub atoms: &'a mut Atoms,
    /// User-agent sheet first, then author sheets in document order.
    pub sheets: &'a [StyleSheet],
    pub index: &'a RuleIndex,
    /// The page the tree came from (for `style` attribute diagnostics).
    pub source: SourceId,
    pub viewport: (f32, f32),
}

/// An element whose style changed in [`restyle`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleChange {
    pub node: NodeId,
    /// Whether layout has to take it in: it [`affects_layout`], or the element started or stopped being rendered.
    pub layout: bool,
    /// Whether only its colors changed ([`only_colors_differ`](crate::only_colors_differ)), so paint can rewrite
    /// them in place. Never with `layout`.
    pub recolor: bool,
}

/// Where [`restyle`] starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestyleRoot {
    pub node: NodeId,
    /// Restyle the whole subtree, matching it again, not only the descendants whose inherited values changed
    /// (which match as they did): what a change needs when selectors could test it from an ancestor's position
    /// ([`RuleIndex::affects_descendants`]).
    pub deep: bool,
}

/// Computes every element's style. Diagnostics found only now (values that are invalid once `var()` is substituted,
/// `style` attributes) are appended to `diags`, once each.
pub fn compute(input: CascadeInput<'_>, diags: &mut Vec<Diagnostic>) -> Styles {
    compute_with(input, diags, Scratch::default())
}

fn compute_with(input: CascadeInput<'_>, diags: &mut Vec<Diagnostic>, scratch: Scratch) -> Styles {
    let mut styles = Styles {
        by_slot: vec![NO_STYLE; input.tree.capacity()],
        ..Styles::default()
    };
    let root = input.tree.root();
    let mut scratch = scratch;
    // The sheets may be new: everything is matched afresh.
    scratch.matched_of.clear();
    scratch.matched_sets.clear();
    scratch.matched_ids.clear();
    let mut c = Cascader::new(input, scratch);
    let start: Vec<(NodeId, bool)> = c.tree.children(root).map(|n| (n, true)).collect();
    c.run(&mut styles, &start, diags, None);
    styles.scratch = c.scratch;
    styles
}

/// Restyles the subtrees under `roots` after the tree, its states or attributes changed, and returns the elements
/// whose style is different. The rest of `styles` is kept: a change costs work in proportion to the elements it
/// can affect. A subtree is only entered past its root when that's `deep`, or when an element's style changed
/// (its children inherit from it).
pub fn restyle(
    input: CascadeInput<'_>,
    styles: &mut Styles,
    roots: &[RestyleRoot],
    diags: &mut Vec<Diagnostic>,
) -> Vec<StyleChange> {
    let mut changes = Vec::new();
    restyle_into(input, styles, roots, diags, &mut changes);
    changes
}

/// [`restyle`], adding the changes to `changes`, so a caller can keep one list from restyle to restyle.
pub fn restyle_into(
    input: CascadeInput<'_>,
    styles: &mut Styles,
    roots: &[RestyleRoot],
    diags: &mut Vec<Diagnostic>,
    changes: &mut Vec<StyleChange>,
) {
    let mut c = Cascader::new(input, std::mem::take(&mut styles.scratch));
    // Outermost first, so a root inside another's subtree sees its ancestors' new styles.
    let mut sorted = std::mem::take(&mut c.scratch.roots);
    sorted.clear();
    sorted.extend_from_slice(roots);
    sorted.sort_by_key(|r| c.tree.ancestors(r.node).count());
    for r in &sorted {
        if c.tree.get(r.node).is_none() {
            continue;
        }
        // A root under `display: none` (or under an element not rendered) stays unstyled.
        let parent = c.tree.node(r.node).parent();
        if parent.is_some_and(|p| p != c.tree.root() && styles.get(p).is_none()) {
            continue;
        }
        c.run(styles, &[(r.node, r.deep)], diags, Some(&mut *changes));
    }
    c.scratch.roots = sorted;
    styles.scratch = c.scratch;
}

/// Elements of an svg drawing.
const SVG_ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "defs",
    "lineargradient",
    "radialgradient",
    "stop",
    "clippath",
    "mask",
    "symbol",
    "use",
    "text",
    "tspan",
];

/// SVG's presentation attributes Sprig reads: each sets the CSS property of the same name, below every author
/// rule. One that doesn't parse is ignored, as in SVG.
const PRESENTATION: &[&str] = &[
    "fill",
    "fill-rule",
    "clip-rule",
    "clip-path",
    "mask",
    "mask-type",
    "fill-opacity",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stop-color",
    "stop-opacity",
    "opacity",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "text-anchor",
    "dominant-baseline",
];

#[cfg(test)]
mod tests;

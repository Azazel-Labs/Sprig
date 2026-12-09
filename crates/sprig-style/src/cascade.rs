//! The cascade: which declarations apply to each element, in which order, and the computed styles they make.

use sprig_hash::{FastHasher, FastMap, FastSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use sprig_dom::{Atom, Atoms, Diagnostic, NodeId, NodeKind, SourceId, Tree};

use crate::computed::{ComputedStyle, DecorationLines, Display, Float, affects_layout};
use crate::props::{self, Decl};
use crate::selector::{MatchAtoms, Selector, matches};
use crate::sheet::{Declaration, InlineScratch, Origin, StyleSheet, decl_error, parse_inline_into};
use crate::token::{Tok, tokenize};
use crate::values::Root;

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
                        index.ancestor_classes.extend(compound.classes.iter().copied());
                        index.ancestor_ids.extend(compound.id);
                        index.ancestor_attrs.extend(compound.attrs.iter().map(|a| a.name));
                        index.ancestor_states |= compound.pseudos.iter().any(|p| p.is_state());
                        index.positional_ancestors |= compound.pseudos.iter().any(|p| p.is_structural());
                    }
                    index.positional |= sel
                        .parts
                        .iter()
                        .any(|(compound, _)| compound.pseudos.iter().any(|p| p.is_structural()));
                    let s = sel.subject();
                    if let Some(id) = s.id {
                        index.by_id.entry(id).or_default().push(e);
                    } else if let Some(&c) = s.classes.first() {
                        index.by_class.entry(c).or_default().push(e);
                    } else if let Some(t) = s.tag {
                        index.by_tag.entry(t).or_default().push(e);
                    } else {
                        index.universal.push(e);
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

/// Matches and cascades one element at a time.
struct Cascader<'a> {
    tree: &'a Tree,
    sheets: &'a [StyleSheet],
    index: &'a RuleIndex,
    source: SourceId,
    viewport: (f32, f32),
    ma: MatchAtoms,
    style_attr: Atom,
    /// Its lists: `svg_tags`, the svg elements, whose presentation attributes are declarations (see
    /// [`PRESENTATION`]); `presentation`, the presentation attributes in this document, with their property names;
    /// `matched`, the rules an element matches as (sheet, rule), in cascade order.
    scratch: Scratch,
}

impl<'a> Cascader<'a> {
    fn new(input: CascadeInput<'a>, mut scratch: Scratch) -> Cascader<'a> {
        let CascadeInput {
            tree,
            atoms,
            sheets,
            index,
            source,
            viewport,
        } = input;
        scratch.svg_tags.clear();
        if atoms.get("svg").is_some() {
            scratch
                .svg_tags
                .extend(SVG_ELEMENTS.iter().filter_map(|n| atoms.get(n)));
        }
        scratch.presentation.clear();
        scratch
            .presentation
            .extend(PRESENTATION.iter().filter_map(|&n| Some((atoms.get(n)?, n))));
        if scratch.vars.len() > SCRATCH_VARS || scratch.customs.len() > SCRATCH_CUSTOMS {
            scratch.vars.clear();
            scratch.customs.clear();
        }
        Cascader {
            tree,
            sheets,
            index,
            source,
            viewport,
            ma: MatchAtoms::new(atoms),
            style_attr: atoms.intern("style"),
            scratch,
        }
    }

    /// Styles the elements in `start` (node, and whether its whole subtree must be restyled), in order, and, in
    /// document order, their descendants as needed. With `changes`, only differences are recorded and unchanged
    /// subtrees are skipped; without, every element is styled.
    fn run(
        &mut self,
        styles: &mut Styles,
        start: &[(NodeId, bool)],
        diags: &mut Vec<Diagnostic>,
        mut changes: Option<&mut Vec<StyleChange>>,
    ) {
        let mut stack = std::mem::take(&mut self.scratch.stack);
        stack.clear();
        // What a restyle starts from changed itself, so it's matched again; below it, what's styled whatever its
        // style does is matched again too, and the rest is only restyled for its parent's sake.
        stack.extend(start.iter().rev().map(|&(node, deep)| (node, deep, true)));
        let document = styles.document();
        while let Some((node, deep, rematch)) = stack.pop() {
            let n = self.tree.node(node);
            let NodeKind::Element(_) = &n.kind else { continue };
            // The parent's style is held by the parent while its children are styled.
            let parent = n.parent().and_then(|p| styles.id(p)).unwrap_or(document);
            let is_root = n.parent() == Some(self.tree.root());
            let styled = self.style_of(node, parent, rematch, styles, diags);
            let style = match styled {
                Styled::Fresh(_) => self.scratch.fresh.as_ref().expect("a fresh style"),
                Styled::Shared(id) => styles.style(id),
            };
            let root = is_root.then(|| Root {
                font_size: style.font_size,
                line_height: style.lh(),
            });
            let hidden = style.display == Display::None;
            if let Some(root) = root {
                styles.root = root;
            }
            let old = styles.take(node);
            let (same, layout) = match (old, styled) {
                (Some(o), Styled::Shared(id)) => self.diff(styles, o, id),
                (Some(o), Styled::Fresh(_)) => {
                    let style = self.scratch.fresh.as_ref().expect("a fresh style");
                    let o = styles.style(o);
                    let same = o == style;
                    (same, !same && affects_layout(o, style))
                }
                (None, _) => (false, true),
            };
            // A change of an element with transitions starts them from what it was.
            if !same
                && changes.is_some()
                && let Some(o) = old
            {
                let new = match styled {
                    Styled::Fresh(_) => self.scratch.fresh.as_ref().expect("a fresh style"),
                    Styled::Shared(id) => styles.style(id),
                };
                let o = styles.style(o);
                let from = (o.transitions.is_some() || new.transitions.is_some())
                    .then(|| crate::transition::AnimatedValues::of(o));
                if let Some(from) = from {
                    styles.transition_from.push((node, from));
                }
            }
            // Children inherit from this element, so they're restyled when it changed; a subtree that was hidden
            // has no styles yet and is styled whole.
            let was_hidden = old.is_none_or(|o| styles.style(o).display == Display::None);
            let new = match styled {
                // A shared style takes the place of an equal one, so the elements share it from now on.
                Styled::Shared(id) => {
                    styles.retain(id);
                    if let Some(o) = old {
                        styles.release(o);
                    }
                    id
                }
                Styled::Fresh(slot) => {
                    let style = self.scratch.fresh.take().expect("a fresh style");
                    let id = if same {
                        old.expect("same as the old style")
                    } else {
                        styles.replace(old, style)
                    };
                    if let Some(slot) = slot {
                        self.scratch.shared[slot].style = Some(styles.retain(id));
                    }
                    id
                }
            };
            styles.set(node, Some(new));
            if let Some(changes) = changes.as_deref_mut() {
                if !same {
                    changes.push(StyleChange { node, layout });
                }
                if hidden {
                    // Nothing under `display: none` is styled.
                    for d in self.tree.descendants(node).skip(1) {
                        if let Some(old) = styles.take(d) {
                            styles.release(old);
                            changes.push(StyleChange { node: d, layout: true });
                        }
                    }
                    continue;
                }
                if !(deep || !same) {
                    continue;
                }
                let deep = deep || was_hidden;
                let start = stack.len();
                stack.extend(self.tree.children(node).map(|c| (c, deep, deep)));
                stack[start..].reverse();
            } else if !hidden {
                let start = stack.len();
                stack.extend(self.tree.children(node).map(|c| (c, true, true)));
                stack[start..].reverse();
            }
        }
        self.scratch.stack = stack;
        // Let go of the styles, so the next restyle can fill the ones nothing shares in place.
        for e in &mut self.scratch.shared {
            for id in [e.parent.take(), e.style.take()].into_iter().flatten() {
                styles.release(id);
            }
        }
        let mut diffed = std::mem::take(&mut self.scratch.diffed);
        for d in diffed.drain(..) {
            styles.release(d.new);
            styles.release(d.old);
        }
        self.scratch.diffed = diffed;
        self.scratch.diffed_next = 0;
    }

    /// Whether an element's `old` style is the same as the shared one it now has, and if not, whether the change
    /// affects layout: remembered, since the elements sharing a style mostly had the same one before it too.
    fn diff(&mut self, styles: &mut Styles, old: StyleId, new: StyleId) -> (bool, bool) {
        if old == new {
            return (true, false);
        }
        let s = &mut self.scratch;
        if let Some(d) = s.diffed.iter().find(|d| d.old == old && d.new == new) {
            return (d.same, d.layout);
        }
        let (o, n) = (styles.style(old), styles.style(new));
        let same = o == n;
        let layout = !same && affects_layout(o, n);
        let d = Diffed {
            old: styles.retain(old),
            new: styles.retain(new),
            same,
            layout,
        };
        let found = (d.same, d.layout);
        if s.diffed.len() < DIFFED {
            s.diffed.push(d);
        } else {
            let gone = std::mem::replace(&mut s.diffed[s.diffed_next], d);
            styles.release(gone.old);
            styles.release(gone.new);
            s.diffed_next = (s.diffed_next + 1) % DIFFED;
        }
        found
    }

    /// The computed style of one element, given its parent's: one made before when it can share it, else a new
    /// one, with the slot to share it in. Unless it's to be matched again (`rematch`), it reuses the rules it
    /// matched last time.
    fn style_of(
        &mut self,
        node: NodeId,
        parent: StyleId,
        rematch: bool,
        styles: &mut Styles,
        diags: &mut Vec<Diagnostic>,
    ) -> Styled {
        let s = &mut self.scratch;
        let reuse = match s.matched_of.get(node.index()) {
            Some(&Some(m)) if !rematch && m.node == node => Some(m),
            _ => None,
        };
        let own = match reuse {
            Some(m) => {
                s.matched.clear();
                s.matched.extend_from_slice(&s.matched_sets[m.set as usize]);
                m.own
            }
            None => self.match_rules(node),
        };
        self.styled(node, parent, own, styles, diags)
    }

    /// Whether an element has declarations of its own (see [`Matched::own`]).
    fn own_declarations(&self, element: &sprig_dom::Element) -> bool {
        let s = &self.scratch;
        (!s.svg_tags.is_empty() && s.svg_tags.contains(&element.tag)) || element.attr(self.style_attr).is_some()
    }

    /// Matches an element's rules into `matched`, in cascade order, and keeps them for the next restyle. Returns
    /// whether it has declarations of its own.
    fn match_rules(&mut self, node: NodeId) -> bool {
        let (tree, sheets, index) = (self.tree, self.sheets, self.index);
        let element = tree.element(node).expect("an element");
        let own = self.own_declarations(element);
        let s = &mut self.scratch;
        s.candidates.clear();
        if let Some(id) = element.id
            && let Some(v) = index.by_id.get(&id)
        {
            s.candidates.extend_from_slice(v);
        }
        for c in &element.classes {
            if let Some(v) = index.by_class.get(c) {
                s.candidates.extend_from_slice(v);
            }
        }
        if let Some(v) = index.by_tag.get(&element.tag) {
            s.candidates.extend_from_slice(v);
        }
        s.candidates.extend_from_slice(&index.universal);
        s.candidates.sort_by_key(|e| e.key);
        s.candidates.dedup_by_key(|e| (e.sheet, e.rule, e.selector));

        s.matched.clear();
        let mut last_rule = None;
        for e in &s.candidates {
            let sheet = &sheets[e.sheet as usize];
            let rule = &sheet.rules[e.rule as usize];
            let sel: &Selector = &rule.selectors[e.selector as usize];
            // A rule whose selectors match twice applies once, at its most specific selector; keys sort so the
            // later duplicate wins, which is the same declarations either way.
            if last_rule == Some((e.sheet, e.rule)) {
                continue;
            }
            if matches(sel, tree, node, &self.ma) {
                last_rule = Some((e.sheet, e.rule));
                s.matched.push((e.sheet, e.rule));
            }
        }
        // Kept for the next restyle, as one of the sets elements have.
        let set = match s.matched_ids.get(&s.matched[..]) {
            Some(&set) => Some(set),
            None if s.matched_sets.len() < MATCHED_SETS => {
                let set = s.matched_sets.len() as u32;
                let rules: Box<[(u32, u32)]> = s.matched.as_slice().into();
                s.matched_ids.insert(rules.clone(), set);
                s.matched_sets.push(rules);
                Some(set)
            }
            None => None,
        };
        if s.matched_of.len() <= node.index() {
            s.matched_of.resize(tree.capacity().max(node.index() + 1), None);
        }
        s.matched_of[node.index()] = set.map(|set| Matched { node, set, own });
        own
    }

    /// The style of one element, given its parent's, its matched rules (in `matched`) and whether it has
    /// declarations of its own (`own`): only then is the element itself read.
    fn styled(
        &mut self,
        node: NodeId,
        parent: StyleId,
        own: bool,
        styles: &mut Styles,
        diags: &mut Vec<Diagnostic>,
    ) -> Styled {
        let (tree, sheets) = (self.tree, self.sheets);
        let element = if own { tree.element(node) } else { None };
        let s = &mut self.scratch;
        // What else the style comes from: inline declarations, and an svg element's presentation attributes.
        let svg = element.is_some_and(|e| !s.svg_tags.is_empty() && s.svg_tags.contains(&e.tag));
        let in_svg = !s.svg_tags.is_empty() && tree.element(node).is_some_and(|e| s.svg_tags.contains(&e.tag));
        // An element's own declarations from a `style` attribute alone are part of what a shared style is found
        // by; an svg element's presentation attributes aren't, so it never shares.
        let inline = match element {
            Some(e) if !svg => Some(e.attr(self.style_attr).map_or("", |a| &*a.value)),
            Some(_) => None,
            None => Some(""),
        };
        let slot = if s.no_share {
            None
        } else if let Some(inline) = inline {
            let mut h = FastHasher::default();
            s.matched.hash(&mut h);
            // Most elements have no `style` attribute: they hash as they did before there was one to hash.
            if !inline.is_empty() {
                inline.hash(&mut h);
            }
            parent.0.hash(&mut h);
            let root = (styles.root.font_size.to_bits(), styles.root.line_height.to_bits());
            root.hash(&mut h);
            let hash = h.finish();
            if s.shared.is_empty() {
                s.shared.resize(SHARED_SLOTS, Shared::default());
            }
            s.shared_clock += 1;
            let set = (hash as usize) % (SHARED_SLOTS / SHARED_WAYS) * SHARED_WAYS;
            let ways = &mut s.shared[set..set + SHARED_WAYS];
            let found = ways.iter_mut().find(|e| {
                e.style.is_some()
                    && e.hash == hash
                    && e.parent == Some(parent)
                    && e.root == root
                    && e.matched == s.matched
                    && e.inline == inline
            });
            if let Some(e) = found {
                e.used = s.shared_clock;
                if e.viewport_dependent {
                    styles.viewport_dependent = true;
                }
                return Styled::Shared(e.style.expect("a style to share"));
            }
            // This element's style takes the set's emptiest or least recently used slot, once it's made.
            let way = (0..SHARED_WAYS)
                .min_by_key(|&w| ways[w].style.as_ref().map_or(0, |_| ways[w].used))
                .expect("a set has slots");
            let slot = set + way;
            let e = &mut s.shared[slot];
            e.used = s.shared_clock;
            e.hash = hash;
            e.root = root;
            e.matched.clear();
            e.matched.extend_from_slice(&s.matched);
            e.inline.clear();
            e.inline.push_str(inline);
            let gone = [e.parent.replace(parent), e.style.take()];
            styles.retain(parent);
            for id in gone.into_iter().flatten() {
                styles.release(id);
            }
            Some(slot)
        } else {
            None
        };
        // The parent's style is read while the rest of the store is written.
        let Styles {
            slab,
            seen,
            root: style_root,
            viewport_dependent,
            ..
        } = styles;
        let (parent_style, style_root) = (&slab[parent.0 as usize], *style_root);
        let mut ctx = Ctx {
            diags,
            seen,
            viewport_dependent: false,
            reported: false,
        };
        let source = self.source;
        let mut inline_decls = std::mem::take(&mut self.scratch.inline);
        inline_decls.clear();
        if let Some(a) = element.and_then(|e| e.attr(self.style_attr)) {
            let mut found = Vec::new();
            parse_inline_into(
                &a.value,
                source,
                a.value_span.start,
                &mut found,
                &mut self.scratch.inline_scratch,
                &mut inline_decls,
            );
            found.into_iter().for_each(|d| ctx.report(d));
        }
        let Scratch {
            matched,
            presentation,
            vars,
            resolved,
            customs,
            custom,
            ..
        } = &mut self.scratch;
        let matched = &*matched;
        let decls = || {
            matched
                .iter()
                .flat_map(|&(s, r)| {
                    let sheet = &sheets[s as usize];
                    sheet.rules[r as usize]
                        .declarations
                        .iter()
                        .map(move |d| (sheet.source, d, true))
                })
                .chain(inline_decls.iter().map(|d| (source, d, false)))
        };
        let mut style = ComputedStyle::inherit(parent_style);
        // An svg element's presentation attributes come before every author rule, as if they were the first.
        if let Some(element) = element.filter(|_| svg) {
            for a in &element.attrs {
                if let Some(&(_, name)) = presentation.iter().find(|(n, _)| *n == a.name)
                    && let Ok(decls) = props::parse_presentation(name, &tokenize(&a.value))
                {
                    for d in &decls {
                        props::apply(&mut style, d, parent_style, style_root, self.viewport);
                    }
                }
            }
        }
        let mut work = Work {
            vars,
            resolved,
            customs,
            custom,
            ctx: &mut ctx,
        };
        cascade_into(&mut style, parent_style, decls, style_root, self.viewport, &mut work);
        style.finish_decorations();
        style.finish_overflow();
        // Svg text doesn't draw decoration lines: one an svg element declares is reported.
        let none = DecorationLines::default();
        if in_svg && style.text_decoration_line != none {
            let declared = decls().rfind(|(_, d, _)| matches!(d.decl, Decl::TextDecorationLine(l) if l != none));
            if let Some((src, d, _)) = declared {
                ctx.report(
                    Diagnostic::warning(
                        "unsupported-value",
                        src,
                        d.span,
                        "svg text doesn't draw decoration lines",
                    )
                    .with_help("draw the line as a `line` or `rect` in the svg, or decorate html text instead"),
                );
            }
        }
        // Nor shadows.
        if in_svg && !style.text_shadow.is_empty() {
            let declared = decls().rfind(|(_, d, _)| matches!(&d.decl, Decl::TextShadow(s) if !s.is_empty()));
            if let Some((src, d, _)) = declared {
                ctx.report(
                    Diagnostic::warning("unsupported-value", src, d.span, "svg text doesn't draw text shadows")
                        .with_help("draw the shadow as a copy of the text, or shadow html text instead"),
                );
            }
        }
        // A float inside an inline element is laid out with the inline's text, not floated.
        if parent_style.display == Display::Inline && style.float != Float::None {
            let declared = decls().rfind(|(_, d, _)| matches!(d.decl, Decl::Float(f) if f != Float::None));
            if let Some((src, d, _)) = declared {
                ctx.report(
                    Diagnostic::warning(
                        "unsupported-value",
                        src,
                        d.span,
                        "a float inside an inline element isn't floated",
                    )
                    .with_help("make the float a child of a block, not of an inline element"),
                );
            }
        }
        if ctx.viewport_dependent {
            *viewport_dependent = true;
        }
        // A style whose inline declarations had something to report isn't shared, so that another element with the
        // same `style` attribute is reported where its own declarations are. (The slot, never filled, is found by
        // nothing.)
        let slot = slot.filter(|_| !(own && ctx.reported));
        if let Some(slot) = slot {
            self.scratch.shared[slot].viewport_dependent = ctx.viewport_dependent;
        }
        self.scratch.inline = inline_decls;
        #[cfg(test)]
        {
            self.scratch.made += 1;
        }
        self.scratch.fresh = Some(style);
        Styled::Fresh(slot)
    }
}

struct Ctx<'a> {
    diags: &'a mut Vec<Diagnostic>,
    seen: &'a mut FastSet<(SourceId, u32, &'static str)>,
    viewport_dependent: bool,
    /// Whether anything was reported, seen before or not.
    reported: bool,
}

impl Ctx<'_> {
    fn report(&mut self, d: Diagnostic) {
        self.reported = true;
        if self.seen.insert((d.source, d.span.start, d.code)) {
            self.diags.push(d);
        }
    }
}

type CustomProperties = Arc<[(Arc<str>, Arc<str>)]>;

/// A `var()` declaration's property, value and custom properties, by address.
type VarKey = (usize, usize, usize);

/// A `var()` declaration resolved against a set of custom properties: its declarations, or `None` if it failed
/// (and was reported). Its value and the properties are kept so their addresses, the key, stay theirs.
#[derive(Clone, Debug)]
struct Resolved {
    _value: Arc<str>,
    _custom: CustomProperties,
    decls: Option<Vec<Decl>>,
}

/// What cascading reuses from element to element.
struct Work<'a, 'c> {
    /// `var()` declarations resolved so far, by the declaration's and the custom properties' addresses:
    /// elements that inherit the same custom properties share the work of substituting and parsing.
    vars: &'a mut FastMap<VarKey, Resolved>,
    /// The element's declarations with `var()`s substituted, in cascade order.
    resolved: &'a mut Vec<Decl>,
    /// See [`Scratch`].
    customs: &'a mut FastSet<CustomProperties>,
    /// The element's custom properties, as they're cascaded.
    custom: &'a mut Vec<(Arc<str>, Arc<str>)>,
    ctx: &'a mut Ctx<'c>,
}

/// Cascades the matched declarations (each with its source, and whether it lives in a style sheet: inline
/// declarations don't outlive the element, so their `var()`s aren't kept) into `style`.
fn cascade_into<'d, I: Iterator<Item = (SourceId, &'d Declaration, bool)>>(
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    matched: impl Fn() -> I,
    root: Root,
    viewport: (f32, f32),
    work: &mut Work<'_, '_>,
) {
    let ctx = &mut *work.ctx;
    // Custom properties first: everything after may refer to them.
    if matched().any(|(_, d, _)| matches!(d.decl, Decl::Custom(..))) {
        let custom = &mut *work.custom;
        custom.clear();
        custom.extend(style.custom.iter().cloned());
        for (_, d, _) in matched() {
            if let Decl::Custom(name, value) = &d.decl {
                custom.retain(|(n, _)| n != name);
                custom.push((name.clone(), value.clone()));
            }
        }
        style.custom = match work.customs.get(&custom[..]) {
            Some(c) => c.clone(),
            None => {
                let c: CustomProperties = custom[..].into();
                work.customs.insert(c.clone());
                c
            }
        };
        custom.clear();
    }
    // Substitute `var()`s, keeping cascade order.
    let resolved = &mut *work.resolved;
    resolved.clear();
    for (src, d, kept) in matched() {
        match &d.decl {
            Decl::Pending { name, value } => {
                let key = (
                    name.as_ptr() as usize,
                    Arc::as_ptr(value).cast::<()>() as usize,
                    Arc::as_ptr(&style.custom).cast::<()>() as usize,
                );
                if kept && let Some(r) = work.vars.get(&key) {
                    resolved.extend(r.decls.iter().flatten().cloned());
                    continue;
                }
                let decls = resolve_var(name, value, style, src, d, ctx);
                resolved.extend(decls.iter().flatten().cloned());
                if kept {
                    work.vars.insert(
                        key,
                        Resolved {
                            _value: value.clone(),
                            _custom: style.custom.clone(),
                            decls,
                        },
                    );
                }
            }
            Decl::Custom(..) => {}
            other => resolved.push(other.clone()),
        }
    }
    // Font size next: other lengths' `em` and `line-height` depend on it.
    if resolved.iter().any(props::uses_viewport) {
        ctx.viewport_dependent = true;
    }
    for d in resolved.iter().filter(|d| props::is_early(d)) {
        props::apply(style, d, parent, root, viewport);
    }
    for d in resolved.iter().filter(|d| !props::is_early(d)) {
        props::apply(style, d, parent, root, viewport);
    }
}

/// A declaration using `var()`, substituted and parsed; `None` (reported) if it can't be.
fn resolve_var(
    name: &'static str,
    value: &str,
    style: &ComputedStyle,
    src: SourceId,
    d: &Declaration,
    ctx: &mut Ctx<'_>,
) -> Option<Vec<Decl>> {
    match substitute(value, style, 0) {
        Some(text) => {
            let toks = tokenize(&text);
            match props::parse(name, &toks) {
                Ok(decls) => Some(decls),
                Err(e) => {
                    ctx.report(decl_error(name, &text, e, src, d.span, d.span));
                    None
                }
            }
        }
        None => {
            ctx.report(
                Diagnostic::error(
                    "undefined-variable",
                    src,
                    d.span,
                    format!("`{value}` refers to a custom property that isn't defined here"),
                )
                .with_help(
                    "define it on this element or an ancestor (`:root { --name: value }`), or give var() a fallback",
                ),
            );
            None
        }
    }
}

/// `value` with every `var(--name, fallback)` replaced; `None` if one is undefined and has no fallback.
pub(crate) fn substitute(value: &str, style: &ComputedStyle, depth: u32) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let toks = tokenize(value);
    let mut out = String::with_capacity(value.len());
    let mut last = 0usize;
    let mut i = 0;
    while i < toks.len() {
        if let Tok::Function(f) = toks[i].tok
            && f.eq_ignore_ascii_case("var")
        {
            // Find the matching `)`.
            let mut depth_p = 0;
            let mut close = None;
            for (k, t) in toks.iter().enumerate().skip(i + 1) {
                match t.tok {
                    Tok::Function(_) | Tok::LParen => depth_p += 1,
                    Tok::RParen if depth_p == 0 => {
                        close = Some(k);
                        break;
                    }
                    Tok::RParen => depth_p -= 1,
                    _ => {}
                }
            }
            let close = close?;
            let inner = &toks[i + 1..close];
            let name = inner.iter().find_map(|t| match t.tok {
                Tok::Ident(n) if n.starts_with("--") => Some(n),
                _ => None,
            })?;
            let fallback = inner.iter().position(|t| t.tok == Tok::Comma).map(|c| {
                let from = inner.get(c + 1).map_or(toks[close].span.start, |t| t.span.start) as usize;
                value[from..toks[close].span.start as usize].trim().to_string()
            });
            let replacement = match style.custom_property(name) {
                Some(v) => substitute(v, style, depth + 1)?,
                None => substitute(&fallback?, style, depth + 1)?,
            };
            out.push_str(&value[last..toks[i].span.start as usize]);
            out.push_str(&replacement);
            last = toks[close].span.end as usize;
            i = close + 1;
            continue;
        }
        i += 1;
    }
    out.push_str(&value[last..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computed::{FontStyle, LineHeight};
    use crate::sheet::parse_sheet;
    use crate::values::{Color, ColorValue, Length, LengthAuto, Size};
    use sprig_dom::parse;

    struct Doc {
        tree: Tree,
        atoms: Atoms,
        styles: Styles,
        diags: Vec<Diagnostic>,
        sheets: Vec<StyleSheet>,
        index: RuleIndex,
    }

    fn doc(html: &str, css: &str) -> Doc {
        let mut atoms = Atoms::default();
        let m = parse(SourceId(0), html, &mut atoms);
        let mut diags = m.diagnostics.clone();
        let ua = parse_sheet(
            crate::USER_AGENT_CSS,
            SourceId(1),
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut diags,
        );
        let author = parse_sheet(css, SourceId(2), 0, Origin::Author, &mut atoms, &mut diags);
        let sheets = vec![ua, author];
        let index = RuleIndex::new(&sheets);
        let styles = compute(
            CascadeInput {
                tree: &m.tree,
                atoms: &mut atoms,
                sheets: &sheets,
                index: &index,
                source: SourceId(0),
                viewport: (800.0, 600.0),
            },
            &mut diags,
        );
        Doc {
            tree: m.tree,
            atoms,
            styles,
            diags,
            sheets,
            index,
        }
    }

    impl Doc {
        fn node(&self, id: &str) -> NodeId {
            let a = self.atoms.get(id).unwrap();
            self.tree
                .descendants(self.tree.root())
                .find(|&n| self.tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap()
        }

        fn by_id(&self, id: &str) -> &ComputedStyle {
            self.styles.get(self.node(id)).unwrap()
        }

        /// Adds a class to an element and restyles, as a host would; returns the ids of the changed elements.
        fn add_class(&mut self, id: &str, class: &str) -> Vec<String> {
            let node = self.node(id);
            let c = self.atoms.intern(class);
            self.tree.element_mut(node).unwrap().classes.push(c);
            let deep = self.index.affects_descendants(Feature::Class(c));
            let changes = restyle(
                CascadeInput {
                    tree: &self.tree,
                    atoms: &mut self.atoms,
                    sheets: &self.sheets,
                    index: &self.index,
                    source: SourceId(0),
                    viewport: (800.0, 600.0),
                },
                &mut self.styles,
                &[RestyleRoot { node, deep }],
                &mut self.diags,
            );
            changes
                .iter()
                .map(|c| {
                    let e = self.tree.element(c.node).unwrap();
                    e.id.map_or_else(
                        || self.atoms.name(e.tag).to_string(),
                        |i| self.atoms.name(i).to_string(),
                    )
                })
                .collect()
        }
    }

    /// Every element's style, cascaded again without sharing.
    fn unshared(d: &mut Doc) -> Styles {
        let scratch = Scratch {
            no_share: true,
            ..Scratch::default()
        };
        let input = CascadeInput {
            tree: &d.tree,
            atoms: &mut d.atoms,
            sheets: &d.sheets,
            index: &d.index,
            source: SourceId(0),
            viewport: (800.0, 600.0),
        };
        compute_with(input, &mut Vec::new(), scratch)
    }

    fn assert_same_as_unshared(d: &mut Doc) {
        let fresh = unshared(d);
        for n in d.tree.descendants(d.tree.root()) {
            assert_eq!(d.styles.get(n), fresh.get(n), "{n:?}");
        }
        assert_counted(&d.styles);
        assert_counted(&fresh);
    }

    /// Between restyles, each style is held once by each element that has it (and the document's by the store),
    /// and the entries nothing holds are the free ones, each once.
    fn assert_counted(styles: &Styles) {
        let mut held = vec![0u32; styles.slab.len()];
        for &i in styles.by_slot.iter().filter(|&&i| i != NO_STYLE) {
            held[i as usize] += 1;
        }
        if let Some(d) = styles.document {
            held[d.0 as usize] += 1;
        }
        assert_eq!(held, styles.refs, "counts");
        let mut free = styles.free.clone();
        free.sort_unstable();
        let unheld: Vec<u32> = (0..held.len() as u32).filter(|&i| held[i as usize] == 0).collect();
        assert_eq!(free, unheld, "free entries");
    }

    #[test]
    fn shared_styles_match_unshared_ones() {
        let html = r#"<ul id="l"><li>a</li><li class="x">b</li><li>c</li><li style="color: red">d</li><li>e</li></ul>
            <div id="p1" style="font-size: 20px"><span>f</span><span>g</span></div>
            <div id="p2"><span>h</span><span>i</span></div>
            <div id="p3" class="x"><span>j</span><span class="x">k</span></div>"#;
        let css = ":root { --c: blue } .dark { --c: white } li { color: var(--c); padding: 1em }
                   li:first-child { margin: 2px } .x { font-size: 1.5em } span { border: 1px solid var(--c) }
                   .dark .x span { padding: 3px }";
        let mut d = doc(html, css);
        assert_same_as_unshared(&mut d);
        // Siblings that match the same rules under the same parent share one style.
        let l = d.node("l");
        let items: Vec<NodeId> = d.tree.children(l).filter(|&n| d.tree.element(n).is_some()).collect();
        let id = |d: &Doc, n| d.styles.id(n).unwrap();
        assert_eq!(id(&d, items[2]), id(&d, items[4]));
        assert_ne!(id(&d, items[0]), id(&d, items[2]));
        // After restyles, too.
        let root = d
            .tree
            .children(d.tree.root())
            .find(|&n| d.tree.element(n).is_some())
            .unwrap();
        let dark = d.atoms.intern("dark");
        d.tree.element_mut(root).unwrap().classes.push(dark);
        let input = CascadeInput {
            tree: &d.tree,
            atoms: &mut d.atoms,
            sheets: &d.sheets,
            index: &d.index,
            source: SourceId(0),
            viewport: (800.0, 600.0),
        };
        restyle(
            input,
            &mut d.styles,
            &[RestyleRoot { node: root, deep: true }],
            &mut d.diags,
        );
        assert_same_as_unshared(&mut d);
        d.add_class("p2", "x");
        assert_same_as_unshared(&mut d);
    }

    /// Elements restyled only for their parent's sake reuse the rules they matched; one that changed itself
    /// too, in the same restyle, is matched again.
    #[test]
    fn restyles_reuse_matched_rules_only_where_nothing_else_changed() {
        // The last paragraph has declarations of its own, which it keeps when its matched rules are reused.
        let html = r#"<div id="a"><p id="b">x<span id="c">y</span></p><p id="d" style="border: 2px solid var(--c, green)">z</p></div>"#;
        let css = ".warm { color: orange; --c: red } span { border: 1px solid var(--c, blue) } .big { font-size: 2em }
                   p { padding: 1em }";
        let mut d = doc(html, css);
        for k in 0..4 {
            let (a, c) = (d.node("a"), d.node("c"));
            let (warm, big) = (d.atoms.intern("warm"), d.atoms.intern("big"));
            let toggle = |e: &mut sprig_dom::Element, class| match e.classes.iter().position(|&x| x == class) {
                Some(i) => _ = e.classes.remove(i),
                None => e.classes.push(class),
            };
            toggle(d.tree.element_mut(a).unwrap(), warm);
            if k % 2 == 0 {
                toggle(d.tree.element_mut(c).unwrap(), big);
            }
            // The outer root isn't deep: its children are restyled for its sake; the span is a root of its own.
            restyle(
                CascadeInput {
                    tree: &d.tree,
                    atoms: &mut d.atoms,
                    sheets: &d.sheets,
                    index: &d.index,
                    source: SourceId(0),
                    viewport: (800.0, 600.0),
                },
                &mut d.styles,
                &[
                    RestyleRoot { node: c, deep: false },
                    RestyleRoot { node: a, deep: false },
                ],
                &mut d.diags,
            );
            assert_same_as_unshared(&mut d);
        }
    }

    #[test]
    fn restyle_changes_only_what_a_class_reaches() {
        let html = r#"<div id="a"><p id="b">x</p><p id="c">y</p></div><div id="d"><p id="e">z</p></div>"#;
        let css = ".on { background: red } .warm { color: orange } .dark p { color: white }";
        let mut d = doc(html, css);
        // A paint-only class: just the element.
        assert_eq!(d.add_class("a", "on"), ["a"]);
        // An inherited property: the element and the children that inherit it.
        assert_eq!(d.add_class("d", "warm"), ["d", "e"]);
        assert_eq!(d.by_id("e").color, d.by_id("d").color);
        // A class tested from an ancestor's position: the subtree is matched again, and only what changed is
        // reported.
        assert_eq!(d.add_class("a", "dark"), ["b", "c"]);
        assert_eq!(d.by_id("b").color, Color::WHITE);
        // A class no rule mentions changes nothing.
        assert!(d.add_class("e", "nothing").is_empty());
    }

    #[test]
    fn restyled_themes_match_a_fresh_cascade() {
        let html = r#"<div id="a"><p id="b" style="--x: 3px; border: var(--x) solid var(--line)">x</p>
            <p id="c">y</p></div>"#;
        let css = ":root { --fg: black; --line: gray } .dark { --fg: white; --line: #333 }                    div { color: var(--fg); padding: var(--pad, 2px) } p { border-color: var(--line) }                    .dark p { --pad: 5px; padding: var(--pad) }";
        let mut d = doc(html, css);
        // Back and forth, so what a restyle keeps (resolved `var()`s, sets of custom properties) is used again.
        for k in 0..6 {
            let a = d.node("a");
            let dark = d.atoms.intern("dark");
            let classes = &mut d.tree.element_mut(a).unwrap().classes;
            if k % 2 == 0 {
                classes.push(dark);
            } else {
                classes.clear();
            }
            restyle(
                CascadeInput {
                    tree: &d.tree,
                    atoms: &mut d.atoms,
                    sheets: &d.sheets,
                    index: &d.index,
                    source: SourceId(0),
                    viewport: (800.0, 600.0),
                },
                &mut d.styles,
                &[RestyleRoot { node: a, deep: true }],
                &mut d.diags,
            );
            let fresh = compute(
                CascadeInput {
                    tree: &d.tree,
                    atoms: &mut d.atoms,
                    sheets: &d.sheets,
                    index: &d.index,
                    source: SourceId(0),
                    viewport: (800.0, 600.0),
                },
                &mut d.diags,
            );
            for n in d.tree.descendants(d.tree.root()) {
                assert_eq!(d.styles.get(n), fresh.get(n), "step {k}");
            }
            assert_counted(&d.styles);
            let b = d.by_id("b");
            assert_eq!(b.color, if k % 2 == 0 { Color::WHITE } else { Color::BLACK });
        }
    }

    #[test]
    fn restyle_hides_and_shows_subtrees() {
        let html = r#"<div id="a"><p id="b">x</p></div>"#;
        let mut d = doc(html, ".gone { display: none }");
        let b = d.node("b");
        assert_eq!(d.add_class("a", "gone"), ["a", "b"]);
        assert!(d.styles.get(b).is_none());
        assert_counted(&d.styles);
        let a = d.node("a");
        d.tree.element_mut(a).unwrap().classes.clear();
        let changes = restyle(
            CascadeInput {
                tree: &d.tree,
                atoms: &mut d.atoms,
                sheets: &d.sheets,
                index: &d.index,
                source: SourceId(0),
                viewport: (800.0, 600.0),
            },
            &mut d.styles,
            &[RestyleRoot { node: a, deep: false }],
            &mut d.diags,
        );
        assert_eq!(changes.len(), 2);
        assert!(d.styles.get(b).is_some());
        assert_counted(&d.styles);
    }

    #[test]
    fn specificity_then_order_then_inline() {
        let d = doc(
            r#"<div id="a" class="x y" style="padding-left: 9px"></div>"#,
            "#a { color: red } .x.y { color: blue; padding: 1px } div { color: green } .x { padding: 2px }",
        );
        let s = d.by_id("a");
        assert_eq!(s.color, Color::from_hex(0xff0000));
        assert_eq!(
            s.padding,
            [Length::Px(1.0), Length::Px(1.0), Length::Px(1.0), Length::Px(9.0)]
        );
        assert_eq!(s.display, Display::Block);
    }

    #[test]
    fn inheritance_and_relative_font_sizes() {
        let d = doc(
            r#"<html><body><p id="p">x<em id="e">y</em></p></body></html>"#,
            "html { font-size: 20px } p { font-size: 1.5em; color: #123456; line-height: 1.2em } em { font-size: 2rem }",
        );
        let p = d.by_id("p");
        assert_eq!(p.font_size, 30.0);
        assert_eq!(p.line_height, LineHeight::Px(36.0));
        let e = d.by_id("e");
        assert_eq!(e.font_size, 40.0);
        assert_eq!(e.color, Color::from_hex(0x123456));
        assert_eq!(e.font_style, FontStyle::Italic);
        assert_eq!(e.line_height, LineHeight::Px(36.0));
        assert_eq!(d.styles.root.font_size, 20.0);
    }

    #[test]
    fn custom_properties_and_fallbacks() {
        let d = doc(
            r#"<div id="a"><div id="b"></div><div id="c"></div></div>"#,
            ":root { --gap: 4px } #a { --fg: var(--base, #00ff00); color: var(--fg); margin: var(--gap) auto }
             #b { --gap: 8px; padding: var(--gap) } #c { color: var(--missing) }",
        );
        let a = d.by_id("a");
        assert_eq!(a.color, Color::from_hex(0x00ff00));
        assert_eq!(a.margin[0], LengthAuto::Length(Length::Px(4.0)));
        assert_eq!(a.margin[1], LengthAuto::Auto);
        assert_eq!(d.by_id("b").padding[0], Length::Px(8.0));
        assert_eq!(d.diags.iter().filter(|d| d.code == "undefined-variable").count(), 1);
        assert_eq!(
            d.by_id("c").color,
            Color::from_hex(0x00ff00),
            "inherits when its own var() fails"
        );
    }

    #[test]
    fn math_functions_take_custom_properties() {
        let d = doc(
            r#"<div id="a"></div>"#,
            ":root { --gap: 4px; --n: 3 } #a { padding: calc(var(--gap) * var(--n)) max(var(--gap), 10%) }",
        );
        let a = d.by_id("a");
        assert_eq!(a.padding[0], Length::Px(12.0));
        let Length::Calc(c) = a.padding[1] else {
            panic!("{:?}", a.padding[1])
        };
        let ctx = a.length_ctx(d.styles.root, (800.0, 600.0));
        assert_eq!(c.resolve(100.0, &ctx), 10.0);
        assert_eq!(c.resolve(10.0, &ctx), 4.0);
    }

    #[test]
    fn hidden_and_display_none_subtrees_have_no_style() {
        let d = doc(r#"<div id="a" hidden><span id="s">x</span></div><p id="p"></p>"#, "");
        assert_eq!(d.by_id("a").display, Display::None);
        let s = d.atoms.get("s").unwrap();
        let n = d
            .tree
            .descendants(d.tree.root())
            .find(|&n| d.tree.element(n).is_some_and(|e| e.id == Some(s)))
            .unwrap();
        assert!(d.styles.get(n).is_none());
        assert_eq!(d.by_id("p").margin[0], LengthAuto::Length(Length::Em(1.0)));
    }

    #[test]
    fn button_shrinks_to_fit() {
        let d = doc(r#"<button id="b">Go</button>"#, "");
        let b = d.by_id("b");
        assert_eq!(b.width, Size::FitContent);
        assert!(matches!(b.background_color, ColorValue::Color(_)));
    }

    /// Siblings' subtrees share their styles, even when the styles they alternate between (a card's label, then
    /// its button) hash alike: a restyle makes each once.
    #[test]
    fn alternating_styles_are_shared() {
        let mut html = String::from(r#"<div id="a">"#);
        for i in 0..50 {
            html.push_str(&format!(
                r#"<div class="card"><p class="label">L{i}</p><p class="value">{i}</p><button>Open</button></div>"#
            ));
        }
        html.push_str("</div>");
        let css = ":root { --panel: white; --line: gray } .dark { --panel: black; --line: #333 }
            .card { background: var(--panel); border: 1px solid var(--line); padding: 8px }
            .label { margin: 0; font-size: 11px } .value { margin: 2px 0 6px; font-size: 18px }
            button { padding: 2px 8px; border: 1px solid var(--line); background: var(--panel) }";
        let mut d = doc(&html, css);
        let a = d.node("a");
        let dark = d.atoms.intern("dark");
        d.tree.element_mut(a).unwrap().classes.push(dark);
        d.styles.scratch.made = 0;
        let changes = restyle(
            CascadeInput {
                tree: &d.tree,
                atoms: &mut d.atoms,
                sheets: &d.sheets,
                index: &d.index,
                source: SourceId(0),
                viewport: (800.0, 600.0),
            },
            &mut d.styles,
            &[RestyleRoot { node: a, deep: false }],
            &mut d.diags,
        );
        assert_eq!(changes.len(), 201);
        // The grid, then a card, its label, value and button.
        assert_eq!(d.styles.scratch.made, 5);
    }

    /// Elements with the same `style` attribute share a style as elements matching the same rules do; one whose
    /// inline declarations have something to report doesn't, so each is reported where it's written.
    #[test]
    fn inline_styles_are_shared() {
        let mut html = String::from(r#"<div id="a">"#);
        for i in 0..40 {
            let color = if i % 2 == 0 { "red" } else { "blue" };
            html.push_str(&format!(
                r#"<div style="padding: 4px; background: {color}"><p style="margin: 0">L{i}</p></div>"#
            ));
        }
        html.push_str(r#"<p style="margin: 0; float: sideways">x</p><p style="margin: 0; float: sideways">y</p>"#);
        html.push_str("</div>");
        let mut d = doc(&html, "");
        let a = d.node("a");
        let bad = d.diags.iter().filter(|g| g.code == "invalid-value").count();
        assert_eq!(bad, 2, "{:?}", d.diags);
        d.styles.scratch.made = 0;
        restyle(
            CascadeInput {
                tree: &d.tree,
                atoms: &mut d.atoms,
                sheets: &d.sheets,
                index: &d.index,
                source: SourceId(0),
                viewport: (800.0, 600.0),
            },
            &mut d.styles,
            &[RestyleRoot { node: a, deep: true }],
            &mut d.diags,
        );
        // The outer div, a red and a blue box, the paragraph in each, and the two with a mistake each.
        assert_eq!(d.styles.scratch.made, 7);
        let boxes: Vec<NodeId> = d.tree.children(a).collect();
        let background = |n: NodeId| d.styles.get(n).unwrap().background_color;
        assert_eq!(background(boxes[0]), background(boxes[2]));
        assert_ne!(background(boxes[0]), background(boxes[1]));
    }

    /// Elements changing from one shared style to another are told apart from the rest just as each would be
    /// alone: the same or not, and changed in layout or not.
    #[test]
    fn shared_changes_are_told_as_alone() {
        let mut html = String::from(r#"<div id="a">"#);
        for i in 0..30 {
            html.push_str(&format!(
                r#"<div class="card"><p class="label">L{i}</p><p class="value">{i}</p><button>Open</button></div>"#
            ));
        }
        html.push_str("</div>");
        let css = ":root { --panel: white; --line: gray } .dark { --panel: black; --line: #333 }
            .card { background: var(--panel); border: 1px solid var(--line); padding: 8px }
            .label { margin: 0; font-size: 11px } .value { margin: 2px 0 6px; font-size: 18px }
            .dark .value { font-size: 20px } .dark .card:nth-child(3n) .label { color: red }
            button { padding: 2px 8px; border: 1px solid var(--line); background: var(--panel) }";
        let mut d = doc(&html, css);
        let a = d.node("a");
        let dark = d.atoms.intern("dark");
        for step in 0..4 {
            let classes = &mut d.tree.element_mut(a).unwrap().classes;
            if step % 2 == 0 {
                classes.push(dark);
            } else {
                classes.retain(|c| *c != dark);
            }
            let nodes: Vec<NodeId> = d.tree.descendants(a).collect();
            let before: Vec<Option<ComputedStyle>> = nodes.iter().map(|&n| d.styles.get(n).cloned()).collect();
            let changes = restyle(
                CascadeInput {
                    tree: &d.tree,
                    atoms: &mut d.atoms,
                    sheets: &d.sheets,
                    index: &d.index,
                    source: SourceId(0),
                    viewport: (800.0, 600.0),
                },
                &mut d.styles,
                &[RestyleRoot {
                    node: a,
                    deep: d.index.affects_descendants(Feature::Class(dark)),
                }],
                &mut d.diags,
            );
            let mut want = Vec::new();
            for (&n, old) in nodes.iter().zip(&before) {
                let (Some(old), Some(new)) = (old, d.styles.get(n)) else {
                    continue;
                };
                if old != new {
                    want.push(StyleChange {
                        node: n,
                        layout: affects_layout(old, new),
                    });
                }
            }
            let mut got = changes.clone();
            got.sort_by_key(|c| c.node);
            want.sort_by_key(|c| c.node);
            assert_eq!(got, want, "step {step}");
            assert!(got.iter().any(|c| c.layout) && got.iter().any(|c| !c.layout));
        }
    }
}

//! The cascader: matching rules to elements, sharing styles between alike elements, and diffing restyles.

use super::*;
use crate::only_colors_differ;

/// Matches and cascades one element at a time.
pub(crate) struct Cascader<'a> {
    pub(crate) tree: &'a Tree,
    pub(crate) sheets: &'a [StyleSheet],
    pub(crate) index: &'a RuleIndex,
    pub(crate) source: SourceId,
    pub(crate) viewport: (f32, f32),
    pub(crate) ma: MatchAtoms,
    pub(crate) style_attr: Atom,
    /// Its lists: `svg_tags`, the svg elements, whose presentation attributes are declarations (see
    /// [`PRESENTATION`]); `presentation`, the presentation attributes in this document, with their property names;
    /// `matched`, the rules an element matches as (sheet, rule), in cascade order.
    pub(crate) scratch: Scratch,
}

impl<'a> Cascader<'a> {
    pub(crate) fn new(input: CascadeInput<'a>, mut scratch: Scratch) -> Cascader<'a> {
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
    pub(crate) fn run(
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
            let (same, layout, recolor) = match (old, styled) {
                (Some(o), Styled::Shared(id)) => self.diff(styles, o, id),
                (Some(o), Styled::Fresh(_)) => {
                    let style = self.scratch.fresh.as_ref().expect("a fresh style");
                    let o = styles.style(o);
                    let same = o == style;
                    let layout = !same && affects_layout(o, style);
                    (same, layout, !same && !layout && only_colors_differ(o, style))
                }
                (None, _) => (false, true, false),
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
            if styles.style(new).generated.is_some() {
                styles.generated.push(node);
            }
            if let Some(changes) = changes.as_deref_mut() {
                if !same {
                    changes.push(StyleChange { node, layout, recolor });
                }
                if hidden {
                    // Nothing under `display: none` is styled.
                    for d in self.tree.descendants(node).skip(1) {
                        if let Some(old) = styles.take(d) {
                            styles.release(old);
                            changes.push(StyleChange {
                                node: d,
                                layout: true,
                                recolor: false,
                            });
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
    /// affects layout and whether it's only of colors: remembered, since the elements sharing a style mostly had
    /// the same one before it too.
    pub(crate) fn diff(&mut self, styles: &mut Styles, old: StyleId, new: StyleId) -> (bool, bool, bool) {
        if old == new {
            return (true, false, false);
        }
        let s = &mut self.scratch;
        if let Some(d) = s.diffed.iter().find(|d| d.old == old && d.new == new) {
            return (d.same, d.layout, d.recolor);
        }
        let (o, n) = (styles.style(old), styles.style(new));
        let same = o == n;
        let layout = !same && affects_layout(o, n);
        let recolor = !same && !layout && only_colors_differ(o, n);
        let d = Diffed {
            old: styles.retain(old),
            new: styles.retain(new),
            same,
            layout,
            recolor,
        };
        let found = (d.same, d.layout, d.recolor);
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
    pub(crate) fn style_of(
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
        // Rules reused are found by their set's index, and copied out only to make a style with.
        let (own, set, copied) = match reuse {
            Some(m) => (m.own, m.set, false),
            None => {
                let own = self.match_rules(node);
                let set = self.scratch.matched_of[node.index()].map_or(NO_SET, |m| m.set);
                (own, set, true)
            }
        };
        self.styled(node, parent, own, set, copied, styles, diags)
    }

    /// Whether an element has declarations of its own (see [`Matched::own`]).
    pub(crate) fn own_declarations(&self, element: &sprig_dom::Element) -> bool {
        let s = &self.scratch;
        (!s.svg_tags.is_empty() && s.svg_tags.contains(&element.tag)) || element.attr(self.style_attr).is_some()
    }

    /// Matches an element's rules into `matched`, in cascade order, and keeps them for the next restyle. Returns
    /// whether it has declarations of its own.
    pub(crate) fn match_rules(&mut self, node: NodeId) -> bool {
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
            // A rule for a pseudo-element joins the set with its kind in the rule's top bits.
            let rule = e.rule | (sel.element as u32) << KIND_SHIFT;
            if last_rule == Some((e.sheet, rule)) {
                continue;
            }
            if matches(sel, tree, node, &self.ma) {
                last_rule = Some((e.sheet, rule));
                s.matched.push((e.sheet, rule));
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

    /// The style of one element, given its parent's, its matched rules (set `set` of `matched_sets`, or
    /// [`NO_SET`]; in `matched` too when `copied`, and always without a set) and whether it has declarations of
    /// its own (`own`): only then is the element itself read.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn styled(
        &mut self,
        node: NodeId,
        parent: StyleId,
        own: bool,
        set: u32,
        copied: bool,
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
            // By the set's index when there's one: hashing and comparing it is cheaper than its rules.
            if set == NO_SET {
                s.matched.hash(&mut h);
            } else {
                set.hash(&mut h);
            }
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
            let ways_at = (hash as usize) % (SHARED_SLOTS / SHARED_WAYS) * SHARED_WAYS;
            let ways = &mut s.shared[ways_at..ways_at + SHARED_WAYS];
            let found = ways.iter_mut().find(|e| {
                e.style.is_some()
                    && e.hash == hash
                    && e.parent == Some(parent)
                    && e.root == root
                    && e.set == set
                    && (set != NO_SET || e.matched == s.matched)
                    && e.inline.len() == inline.len()
                    && (inline.is_empty() || e.inline == inline)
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
            let slot = ways_at + way;
            let e = &mut s.shared[slot];
            e.used = s.shared_clock;
            e.hash = hash;
            e.root = root;
            e.set = set;
            e.matched.clear();
            if set == NO_SET {
                e.matched.extend_from_slice(&s.matched);
            }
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
        if !copied {
            s.matched.clear();
            s.matched.extend_from_slice(&s.matched_sets[set as usize]);
        }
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
        // The declarations of the rules for the element (kind 0) or for one of its pseudo-elements.
        let decls_of = |kind: u32| {
            matched
                .iter()
                .filter(move |&&(_, r)| r >> KIND_SHIFT == kind)
                .flat_map(|&(s, r)| {
                    let sheet = &sheets[s as usize];
                    sheet.rules[(r & RULE_BITS) as usize]
                        .declarations
                        .iter()
                        .map(move |d| (sheet.source, d, true))
                })
        };
        let decls = || decls_of(0).chain(inline_decls.iter().map(|d| (source, d, false)));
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
        // `::before` and `::after` inherit from the element, and are kept in its style when they have content
        // and are displayed.
        if matched.iter().any(|&(_, r)| r >> KIND_SHIFT != 0) {
            let mut generate = |kind: u32| {
                if !matched.iter().any(|&(_, r)| r >> KIND_SHIFT == kind) {
                    return None;
                }
                let mut pseudo = ComputedStyle::inherit(&style);
                cascade_into(
                    &mut pseudo,
                    &style,
                    || decls_of(kind),
                    style_root,
                    self.viewport,
                    &mut work,
                );
                pseudo.finish_decorations();
                pseudo.finish_overflow();
                // Their styles are made with the element's, so nothing runs their transitions or animations yet.
                if pseudo.transitions.is_some() || pseudo.animations.is_some() {
                    let moving = decls_of(kind).rfind(|(_, d, _)| {
                        matches!(
                            d.decl,
                            Decl::TransitionProperty(_) | Decl::TransitionDuration(_) | Decl::AnimationName(_)
                        )
                    });
                    if let Some((src, d, _)) = moving {
                        work.ctx.report(
                            Diagnostic::warning(
                                "unsupported-value",
                                src,
                                d.span,
                                "`::before` and `::after` don't transition or animate yet",
                            )
                            .with_help(
                                "transition or animate a real element, such as a `span` in place of the pseudo-element",
                            ),
                        );
                    }
                    pseudo.transitions = None;
                    pseudo.animations = None;
                }
                (matches!(pseudo.content, Content::Parts(_)) && pseudo.display != Display::None).then_some(pseudo)
            };
            let before = generate(PseudoElement::Before as u32);
            let after = generate(PseudoElement::After as u32);
            if before.is_some() || after.is_some() {
                style.generated = Some(Arc::new(Generated { before, after }));
            }
        }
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

pub(crate) struct Ctx<'a> {
    pub(crate) diags: &'a mut Vec<Diagnostic>,
    pub(crate) seen: &'a mut FastSet<(SourceId, u32, &'static str)>,
    pub(crate) viewport_dependent: bool,
    /// Whether anything was reported, seen before or not.
    pub(crate) reported: bool,
}

impl Ctx<'_> {
    pub(crate) fn report(&mut self, d: Diagnostic) {
        self.reported = true;
        if self.seen.insert((d.source, d.span.start, d.code)) {
            self.diags.push(d);
        }
    }
}

pub(crate) type CustomProperties = Arc<[(Arc<str>, Arc<str>)]>;

/// A `var()` declaration's property, value and custom properties, by address.
pub(crate) type VarKey = (usize, usize, usize);

/// A `var()` declaration resolved against a set of custom properties: its declarations, or `None` if it failed
/// (and was reported). Its value and the properties are kept so their addresses, the key, stay theirs.
#[derive(Clone, Debug)]
pub(crate) struct Resolved {
    pub(crate) _value: Arc<str>,
    pub(crate) _custom: CustomProperties,
    pub(crate) decls: Option<Vec<Decl>>,
}

/// What cascading reuses from element to element.
pub(crate) struct Work<'a, 'c> {
    /// `var()` declarations resolved so far, by the declaration's and the custom properties' addresses:
    /// elements that inherit the same custom properties share the work of substituting and parsing.
    pub(crate) vars: &'a mut FastMap<VarKey, Resolved>,
    /// The element's declarations with `var()`s substituted, in cascade order.
    pub(crate) resolved: &'a mut Vec<Decl>,
    /// See [`Scratch`].
    pub(crate) customs: &'a mut FastSet<CustomProperties>,
    /// The element's custom properties, as they're cascaded.
    pub(crate) custom: &'a mut Vec<(Arc<str>, Arc<str>)>,
    pub(crate) ctx: &'a mut Ctx<'c>,
}

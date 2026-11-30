//! The cascade: which declarations apply to each element, in which order, and the computed styles they make.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sprig_dom::{Atom, Atoms, Diagnostic, NodeId, NodeKind, SourceId, Tree};

use crate::computed::{ComputedStyle, Display};
use crate::props::{self, Decl};
use crate::selector::{MatchAtoms, Selector, matches};
use crate::sheet::{Declaration, Origin, StyleSheet, decl_error, parse_inline};
use crate::token::{Tok, tokenize};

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
    by_id: HashMap<Atom, Vec<Entry>>,
    by_class: HashMap<Atom, Vec<Entry>>,
    by_tag: HashMap<Atom, Vec<Entry>>,
    universal: Vec<Entry>,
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
}

/// The computed styles of a document's elements, indexed by node slot.
#[derive(Clone, Debug, Default)]
pub struct Styles {
    by_slot: Vec<Option<Arc<ComputedStyle>>>,
    /// The root element's font size, which `rem` is relative to.
    pub root_font_size: f32,
}

impl Styles {
    /// The style of an element; `None` for text, the document, stale ids and anything inside `display: none`.
    pub fn get(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.by_slot.get(node.index())?.as_deref()
    }

    pub fn get_arc(&self, node: NodeId) -> Option<&Arc<ComputedStyle>> {
        self.by_slot.get(node.index())?.as_ref()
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

/// Computes every element's style. Diagnostics found only now (values that are invalid once `var()` is substituted,
/// `style` attributes) are appended to `diags`, once each.
pub fn compute(input: CascadeInput<'_>, diags: &mut Vec<Diagnostic>) -> Styles {
    let CascadeInput {
        tree,
        atoms,
        sheets,
        index,
        source,
        viewport,
    } = input;
    let ma = MatchAtoms::new(atoms);
    let style_attr = atoms.intern("style");
    let mut styles = Styles {
        by_slot: vec![None; tree.capacity()],
        root_font_size: 16.0,
    };
    let mut seen = HashSet::new();
    let mut ctx = Ctx { diags, seen: &mut seen };
    let document = ComputedStyle::initial();
    let mut candidates: Vec<Entry> = Vec::new();
    // Matched rules as (sheet, rule), in cascade order.
    let mut matched: Vec<(u32, u32)> = Vec::new();

    // Document order, so a parent's style exists before its children's. Subtrees under `display: none` are skipped.
    let mut stack: Vec<NodeId> = tree.children(tree.root()).collect();
    stack.reverse();
    while let Some(node) = stack.pop() {
        let n = tree.node(node);
        let NodeKind::Element(element) = &n.kind else { continue };
        let parent_style = n
            .parent()
            .and_then(|p| styles.by_slot[p.index()].clone())
            .unwrap_or_else(|| Arc::new(document.clone()));
        let is_root = n.parent() == Some(tree.root());

        candidates.clear();
        if let Some(id) = element.id
            && let Some(v) = index.by_id.get(&id)
        {
            candidates.extend_from_slice(v);
        }
        for c in &element.classes {
            if let Some(v) = index.by_class.get(c) {
                candidates.extend_from_slice(v);
            }
        }
        if let Some(v) = index.by_tag.get(&element.tag) {
            candidates.extend_from_slice(v);
        }
        candidates.extend_from_slice(&index.universal);
        candidates.sort_by_key(|e| e.key);
        candidates.dedup_by_key(|e| (e.sheet, e.rule, e.selector));

        matched.clear();
        let mut last_rule = None;
        for e in &candidates {
            let sheet = &sheets[e.sheet as usize];
            let rule = &sheet.rules[e.rule as usize];
            let sel: &Selector = &rule.selectors[e.selector as usize];
            // A rule whose selectors match twice applies once, at its most specific selector; keys sort so the
            // later duplicate wins, which is the same declarations either way.
            if last_rule == Some((e.sheet, e.rule)) {
                continue;
            }
            if matches(sel, tree, node, &ma) {
                last_rule = Some((e.sheet, e.rule));
                matched.push((e.sheet, e.rule));
            }
        }
        let inline_decls = match element.attr(style_attr) {
            Some(a) => {
                let mut found = Vec::new();
                let decls = parse_inline(&a.value, source, a.value_span.start, &mut found);
                found.into_iter().for_each(|d| ctx.report(d));
                decls
            }
            None => Vec::new(),
        };
        let decls = || {
            matched
                .iter()
                .flat_map(|&(s, r)| {
                    let sheet = &sheets[s as usize];
                    sheet.rules[r as usize]
                        .declarations
                        .iter()
                        .map(move |d| (sheet.source, d))
                })
                .chain(inline_decls.iter().map(|d| (source, d)))
        };
        let mut style = ComputedStyle::inherit(&parent_style);
        cascade_into(
            &mut style,
            &parent_style,
            decls,
            styles.root_font_size,
            viewport,
            &mut ctx,
        );
        if is_root {
            styles.root_font_size = style.font_size;
        }
        let hidden = style.display == Display::None;
        styles.by_slot[node.index()] = Some(Arc::new(style));
        if !hidden {
            let start = stack.len();
            stack.extend(tree.children(node));
            stack[start..].reverse();
        }
    }
    styles
}

struct Ctx<'a> {
    diags: &'a mut Vec<Diagnostic>,
    seen: &'a mut HashSet<(SourceId, u32, &'static str)>,
}

impl Ctx<'_> {
    fn report(&mut self, d: Diagnostic) {
        if self.seen.insert((d.source, d.span.start, d.code)) {
            self.diags.push(d);
        }
    }
}

fn cascade_into<'d, I: Iterator<Item = (SourceId, &'d Declaration)>>(
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    matched: impl Fn() -> I,
    root_font_size: f32,
    viewport: (f32, f32),
    ctx: &mut Ctx<'_>,
) {
    // Custom properties first: everything after may refer to them.
    if matched().any(|(_, d)| matches!(d.decl, Decl::Custom(..))) {
        let mut custom: Vec<(Arc<str>, Arc<str>)> = style.custom.to_vec();
        for (_, d) in matched() {
            if let Decl::Custom(name, value) = &d.decl {
                custom.retain(|(n, _)| n != name);
                custom.push((name.clone(), value.clone()));
            }
        }
        style.custom = custom.into();
    }
    // Substitute `var()`s, keeping cascade order.
    let mut resolved: Vec<Decl> = Vec::new();
    for (src, d) in matched() {
        match &d.decl {
            Decl::Pending { name, value } => match substitute(value, style, 0) {
                Some(text) => {
                    let toks = tokenize(&text);
                    match props::parse(name, &toks) {
                        Ok(decls) => resolved.extend(decls),
                        Err(e) => ctx.report(decl_error(name, &text, e, src, d.span, d.span)),
                    }
                }
                None => ctx.report(
                    Diagnostic::error(
                        "undefined-variable",
                        src,
                        d.span,
                        format!("`{value}` refers to a custom property that isn't defined here"),
                    )
                    .with_help("define it on this element or an ancestor (`:root { --name: value }`), or give var() a fallback"),
                ),
            },
            Decl::Custom(..) => {}
            other => resolved.push(other.clone()),
        }
    }
    // Font size next: other lengths' `em` and `line-height` depend on it.
    for d in resolved.iter().filter(|d| props::is_early(d)) {
        props::apply(style, d, parent, root_font_size, viewport);
    }
    for d in resolved.iter().filter(|d| !props::is_early(d)) {
        props::apply(style, d, parent, root_font_size, viewport);
    }
}

/// `value` with every `var(--name, fallback)` replaced; `None` if one is undefined and has no fallback.
fn substitute(value: &str, style: &ComputedStyle, depth: u32) -> Option<String> {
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
        }
    }

    impl Doc {
        fn by_id(&self, id: &str) -> &ComputedStyle {
            let a = self.atoms.get(id).unwrap();
            let n = self
                .tree
                .descendants(self.tree.root())
                .find(|&n| self.tree.element(n).is_some_and(|e| e.id == Some(a)))
                .unwrap();
            self.styles.get(n).unwrap()
        }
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
        assert_eq!(d.styles.root_font_size, 20.0);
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
}

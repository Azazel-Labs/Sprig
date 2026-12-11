use super::*;
use crate::computed::{FontStyle, LineHeight};
use crate::sheet::parse_sheet;
use crate::values::{Color, ColorValue, Length, LengthAuto, Size};
use sprig_dom::parse;

mod logical;
mod wide;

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
                let layout = affects_layout(old, new);
                want.push(StyleChange {
                    node: n,
                    layout,
                    recolor: !layout && crate::only_colors_differ(old, new),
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

#[test]
fn before_and_after_styles_inherit_from_their_element() {
    let mut d = doc(
        r#"<p id="a" class="note">x</p><p id="b">y</p><p id="c" class="empty">z</p>"#,
        r#"p { color: blue; font-size: 20px }
        .note::before { content: "Note: " attr(data-x); font-weight: bold }
        .note:after { content: "!"; display: none }
        p::after { color: red }
        .empty::before { content: none }"#,
    );
    let g = d.by_id("a").generated.clone().expect("a generated box");
    let before = g.before.as_ref().expect("a ::before");
    assert_eq!(before.font_weight, 700);
    assert_eq!(before.font_size, 20.0);
    assert_eq!(before.color, d.by_id("a").color);
    assert_eq!(
        before.content,
        Content::Parts(
            [
                crate::computed::ContentPart::Text("Note: ".into()),
                crate::computed::ContentPart::Attr("data-x".into()),
            ]
            .into()
        )
    );
    // `display: none` and no content generate nothing; nor do the element's own declarations change.
    assert!(g.after.is_none());
    assert!(d.by_id("b").generated.is_none());
    assert!(d.by_id("c").generated.is_none());
    assert_eq!(d.by_id("a").font_weight, d.by_id("b").font_weight);
    assert_same_as_unshared(&mut d);
}

#[test]
fn restyled_pseudo_elements_match_a_fresh_cascade() {
    let css = r#".on::after { content: "\2713  done"; color: green } p::before { content: "-" }"#;
    let mut d = doc(r#"<p id="a">x</p>"#, css);
    assert!(d.by_id("a").generated.as_ref().unwrap().after.is_none());
    let changed = d.add_class("a", "on");
    assert_eq!(changed, ["a"]);
    let fresh = doc(r#"<p id="a" class="on">x</p>"#, css);
    assert_eq!(d.by_id("a").generated, fresh.by_id("a").generated);
    let after = fresh.by_id("a").generated.clone().unwrap().after.clone().unwrap();
    assert_eq!(
        after.content,
        Content::Parts([crate::computed::ContentPart::Text("\u{2713} done".into())].into())
    );
}

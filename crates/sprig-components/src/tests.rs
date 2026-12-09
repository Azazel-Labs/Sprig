use super::*;
use sprig_document::Viewport;

fn page() -> (Document, NodeId) {
    let doc = Document::from_html("app.html", "<body><div id=ui></div></body>");
    let ui = doc.element_by_id("ui").unwrap();
    (doc, ui)
}

/// Every component's markup is one element, and every part it names is there: a text node for a label or a
/// value, an element for the rest.
#[test]
fn every_part_is_where_it_says() {
    let (mut doc, ui) = page();
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    for c in CATALOG {
        let made = kit.insert(&mut doc, ui, None, c).unwrap();
        let tree = doc.tree();
        assert!(tree.element(made.node).is_some(), "{}", c.name);
        let text = |n: Option<NodeId>| n.is_none_or(|n| tree.get(n).is_some_and(|n| n.text().is_some()));
        let element = |n: Option<NodeId>| n.is_none_or(|n| tree.element(n).is_some());
        assert!(text(made.label) && text(made.value), "{}", c.name);
        assert!(element(made.body) && element(made.fill), "{}", c.name);
        assert!(element(made.rail) && element(made.handle), "{}", c.name);
        let p = &c.parts;
        let named = [p.label, p.body, p.value, p.fill, p.rail, p.handle];
        let found = [made.label, made.body, made.value, made.fill, made.rail, made.handle];
        for (n, f) in named.iter().zip(found) {
            assert_eq!(n.is_some(), f.is_some(), "{}", c.name);
        }
    }
}

/// Each component's class is `sp-` and its name, give or take a shortening, and the theme styles it: all but
/// [`HTML`]'s, which holds markup of the page's own.
#[test]
fn classes_are_in_the_theme() {
    for c in CATALOG.iter().filter(|c| **c != HTML) {
        let class = c.markup.split("class=\"sp-").nth(1).unwrap();
        let class = &class[..class.find(['"', ' ']).unwrap()];
        assert!(THEME.contains(&format!(".sp-{class}")), "{} (sp-{class})", c.name);
    }
    assert!(THEME.contains(&format!(".{ROOT_CLASS}")));
}

/// The kit puts the theme and the root class on the page, and a copy of a component looks the same as the markup
/// written by hand.
#[test]
fn copies_look_like_markup_by_hand() {
    let viewport = Viewport {
        width: 320.0,
        height: 200.0,
        auto_height: false,
    };
    let (mut doc, ui) = page();
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    let made = kit.insert(&mut doc, ui, None, &CHECKBOX).unwrap();
    doc.set_text(made.label.unwrap(), "Sound");
    doc.set_class(made.node, "on", true);
    let built = doc.frame(viewport).display_list.clone();

    let mut by_hand = Document::from_html(
        "app.html",
        r#"<body><div id=ui class="sp-root"><button class="sp-check on"><span class="sp-box"></span><span class="sp-label">Sound</span></button></div></body>"#,
    );
    by_hand.set_stylesheet(THEME_NAME, THEME);
    assert_eq!(built, by_hand.frame(viewport).display_list);
    assert!(built.cmds.len() > 2, "the checkbox draws");
}

/// A component of the page's own gets its template parsed once, the first time it's asked for.
#[test]
fn components_of_your_own() {
    const BADGE: Component = Component {
        name: "badge",
        markup: r#"<span class="badge"><b>_</b></span>"#,
        parts: Parts {
            label: Some(&[0, 0]),
            ..NONE
        },
    };
    let (mut doc, ui) = page();
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    let a = kit.template(&mut doc, &BADGE).unwrap();
    let b = kit.template(&mut doc, &BADGE).unwrap();
    assert_eq!(a, b);
    let made = kit.insert(&mut doc, ui, None, &BADGE).unwrap();
    doc.set_text(made.label.unwrap(), "new");
    assert_eq!(doc.tree().get(made.label.unwrap()).unwrap().text(), Some("new"));
    assert_eq!(kit.template(&mut doc, &BUTTON).unwrap(), kit.catalog[1]);
}

#[test]
fn a_kit_needs_an_element() {
    let (mut doc, ui) = page();
    let text = doc.insert_html(ui, None, "words").unwrap()[0];
    assert_eq!(Kit::new(&mut doc, text).unwrap_err(), EditError::Stale);
}

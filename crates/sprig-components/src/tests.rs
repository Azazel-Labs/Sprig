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
    for c in CATALOG.iter().chain(CONTROLS) {
        let made = kit.insert(&mut doc, ui, None, c).unwrap();
        let tree = doc.tree();
        assert!(tree.element(made.node).is_some(), "{}", c.name);
        let text = |n: Option<NodeId>| n.is_none_or(|n| tree.get(n).is_some_and(|n| n.text().is_some()));
        let element = |n: Option<NodeId>| n.is_none_or(|n| tree.element(n).is_some());
        assert!(text(made.label) && text(made.value), "{}", c.name);
        assert!(element(made.body) && element(made.fill), "{}", c.name);
        assert!(element(made.rail) && element(made.handle), "{}", c.name);
        assert!(element(made.icon), "{}", c.name);
        let p = &c.parts;
        let named = [p.label, p.body, p.value, p.fill, p.rail, p.handle, p.icon];
        let found = [
            made.label,
            made.body,
            made.value,
            made.fill,
            made.rail,
            made.handle,
            made.icon,
        ];
        for (n, f) in named.iter().zip(found) {
            assert_eq!(n.is_some(), f.is_some(), "{}", c.name);
        }
    }
}

/// Each component's class is `sp-` and its name, give or take a shortening, and the theme styles it: all but
/// [`HTML`]'s, which holds markup of the page's own.
#[test]
fn classes_are_in_the_theme() {
    for c in CATALOG.iter().chain(CONTROLS).filter(|c| **c != HTML) {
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

/// The theme and every flavor parse without a problem, and each flavor sets every token the theme has.
#[test]
fn flavors_set_every_token() {
    let tokens: Vec<&str> = THEME
        .lines()
        .filter_map(|l| l.trim().strip_prefix("--sp-"))
        .map(|l| &l[..l.find(':').unwrap()])
        .collect();
    assert!(tokens.len() > 30, "{tokens:?}");
    for flavor in Flavor::ALL {
        let mut doc = Document::from_html("app.html", r#"<body><div id="ui"></div></body>"#);
        let ui = doc.element_by_id("ui").unwrap();
        Kit::new(&mut doc, ui).unwrap();
        set_flavor(&mut doc, flavor);
        assert_eq!(doc.diagnostics(), [], "{}", flavor.name());
        assert_eq!(Flavor::from_name(flavor.name()), Some(flavor));
        if flavor == Flavor::Base {
            continue;
        }
        for t in &tokens {
            // The font family and the strong weight are the theme's in all but one or two.
            if matches!(*t, "font" | "weight-strong" | "focus-width") {
                continue;
            }
            assert!(
                flavor.css().contains(&format!("--sp-{t}:")),
                "{} lacks --sp-{t}",
                flavor.name()
            );
        }
    }
}

/// A flavor changes how the components look, and switching back to the base flavor looks as the theme alone.
#[test]
fn switching_flavors() {
    let viewport = Viewport {
        width: 320.0,
        height: 200.0,
        auto_height: false,
    };
    let (mut doc, ui) = page();
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    let made = kit.insert(&mut doc, ui, None, &BUTTON).unwrap();
    doc.set_text(made.label.unwrap(), "Save");
    let base = doc.frame(viewport).display_list.clone();
    let mut looks = vec![base.clone()];
    for flavor in Flavor::ALL.into_iter().skip(1) {
        set_flavor(&mut doc, flavor);
        let look = doc.frame(viewport).display_list.clone();
        assert!(!looks.contains(&look), "{} looks like another flavor", flavor.name());
        looks.push(look);
    }
    set_flavor(&mut doc, Flavor::Base);
    assert_eq!(doc.frame(viewport).display_list, base);
}

/// A flavor set before the kit's theme still comes after it, and wins.
#[test]
fn a_flavor_before_the_theme() {
    let viewport = Viewport {
        width: 320.0,
        height: 200.0,
        auto_height: false,
    };
    let (mut doc, ui) = page();
    set_flavor(&mut doc, Flavor::App);
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    let made = kit.insert(&mut doc, ui, None, &BUTTON).unwrap();
    doc.set_text(made.label.unwrap(), "Save");
    let first = doc.frame(viewport).display_list.clone();

    let (mut other, ui) = page();
    let mut kit = Kit::new(&mut other, ui).unwrap();
    let made = kit.insert(&mut other, ui, None, &BUTTON).unwrap();
    other.set_text(made.label.unwrap(), "Save");
    set_flavor(&mut other, Flavor::App);
    assert_eq!(other.frame(viewport).display_list, first);
}

/// An icon part shows text or an inline svg, switches between them, and draws the same as a fresh page each way.
#[test]
fn icons_are_text_or_svg() {
    let view = Viewport {
        width: 200.0,
        height: 100.0,
        auto_height: false,
    };
    let (mut doc, ui) = page();
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    let made = kit.insert(&mut doc, ui, None, &TOOL).unwrap();
    let icon = made.icon.unwrap();
    doc.set_attr(made.node, "class", Some("sp-tool with-icon"));
    let svg = |doc: &Document| doc.tree().descendants(icon).any(|n| doc.selector(n).starts_with("svg"));
    for shown in [icons::PLAY, "A", icons::STOP, icons::STOP, "B"] {
        set_icon(&mut doc, icon, shown);
        doc.update(view);
        assert_eq!(svg(&doc), shown.starts_with('<'), "{shown}");
        assert_eq!(doc.tree().children(icon).count(), 1, "{shown}");
        let live = doc.current().unwrap().display_list.clone();
        assert_eq!(live, doc.frame(view).display_list, "{shown}");
    }
    let text: String = doc
        .tree()
        .descendants(icon)
        .filter_map(|n| doc.tree().get(n)?.text())
        .collect();
    assert_eq!(text, "B");
    // The svg markup and the theme's rules for it raise nothing (the test page's unquoted id aside).
    let all = doc.diagnostics();
    let raised: Vec<_> = all.iter().filter(|d| d.code != "unquoted-attribute").collect();
    assert!(raised.is_empty(), "{raised:?}");
}

/// A combo's choice sits in the middle of its button, as a select's does, not at its top.
#[test]
fn a_combos_choice_is_centered_in_its_button() {
    let viewport = Viewport {
        width: 320.0,
        height: 200.0,
        auto_height: false,
    };
    let (mut doc, ui) = page();
    let mut kit = Kit::new(&mut doc, ui).unwrap();
    let made = kit.insert(&mut doc, ui, None, &COMBO).unwrap();
    doc.set_text(made.value.unwrap(), "High");
    doc.update(viewport);
    let value = doc.tree().get(made.value.unwrap()).unwrap().parent().unwrap();
    let (button, value) = (
        doc.element_rect(made.handle.unwrap()).unwrap(),
        doc.element_rect(value).unwrap(),
    );
    assert!(value.h < button.h - 4.0, "{value:?} in {button:?}");
    let middle = |r: &sprig_document::Rect| r.y + r.h / 2.0;
    assert!(
        (middle(&value) - middle(&button)).abs() < 0.5,
        "{value:?} in {button:?}"
    );
}

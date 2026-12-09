use sprig_document::{Button, Input, Pointer, User, Viewport};

use super::*;

const PAGE: &str = r#"<html><head><style>body { margin: 0 } .card { padding: 4px; colr: red }</style></head>
<body><main id=app><h1 id=title>Hello</h1><div class="card"><p>A long paragraph of text that goes on past where a label stops</p><span>a</span></div></main></body></html>"#;

fn viewport() -> Viewport {
    Viewport {
        width: 800.0,
        height: 600.0,
        auto_height: false,
    }
}

fn page() -> Document {
    let mut page = Document::from_html("app.html", PAGE);
    page.update(viewport());
    page
}

fn panel() -> (Document, Reflector) {
    let mut panel = Document::from_html("reflector.html", "<body><div id=panel></div></body>");
    let root = panel.element_by_id("panel").unwrap();
    let r = Reflector::mount(&mut panel, root).unwrap();
    (panel, r)
}

#[test]
fn the_outline_is_every_element_in_order() {
    let page = page();
    let lines = outline(&page);
    let labels: Vec<(u16, &str)> = lines.iter().map(|l| (l.depth, l.label.as_str())).collect();
    let at = |sel: &str| labels.iter().find(|(_, l)| l.starts_with(sel)).copied().unwrap();
    assert_eq!(labels[0].1, "html");
    assert_eq!(at("main#app").0 + 1, at("h1#title").0);
    assert_eq!(at("h1#title").1, "h1#title \u{201c}Hello\u{201d}");
    let p = at("p");
    assert!(p.1.ends_with("\u{2026}\u{201d}"), "cut short: {}", p.1);
    assert_eq!(at("div.card").0, at("h1#title").0);
    let order: Vec<&str> = labels.iter().map(|(_, l)| *l).collect();
    let pos = |s: &str| order.iter().position(|l| l.starts_with(s)).unwrap();
    assert!(pos("h1#title") < pos("div.card") && pos("div.card") < pos("p") && pos("p") < pos("span"));
}

#[test]
fn details_of_an_element() {
    let page = page();
    let card = outline(&page)
        .into_iter()
        .find(|l| l.label.starts_with("div.card"))
        .unwrap()
        .node;
    let d = details(&page, card);
    assert_eq!(d.selector, "div.card");
    assert_eq!(d.attrs, [("class".to_owned(), "card".to_owned())]);
    let r = d.rect.unwrap();
    assert!(r.w > 700.0 && r.h > 0.0, "{r:?}");
    let padding = d.style.iter().find(|(k, _)| *k == "padding").unwrap();
    assert!(padding.1.contains('4'), "{padding:?}");
    assert!(d.text.starts_with("A long paragraph"));
}

#[test]
fn problems_are_listed() {
    let page = page();
    let found = problems(&page);
    assert!(found.iter().any(|p| p.contains("colr")), "{found:?}");
}

#[test]
fn the_panel_shows_what_is_picked() {
    let page = page();
    let (mut panel, mut r) = panel();
    r.update(&mut panel);
    r.inspect(&page);
    r.update(&mut panel);
    panel.update(viewport());
    let title = page.element_by_id("title").unwrap();
    let rect = page.element_rect(title).unwrap();
    assert_eq!(r.pick(&page, rect.x + 2.0, rect.y + 2.0), Some(title));
    assert_eq!(r.highlight(&page), Some(rect));
    r.inspect(&page);
    r.update(&mut panel);
    let shown = |panel: &Document, what: &str| {
        let tree = panel.tree();
        tree.descendants(tree.root())
            .any(|n| tree.get(n).and_then(|n| n.text()).is_some_and(|t| t.contains(what)))
    };
    assert!(shown(&panel, "h1#title"));
    assert!(shown(&panel, "problem"));
    // Clicking a line of the outline in the panel picks its element.
    panel.update(viewport());
    let tree = panel.tree();
    let line = tree
        .descendants(tree.root())
        .find(|&n| {
            panel.selector(n).contains("rf-line")
                && tree.descendants(n).any(|t| {
                    tree.get(t)
                        .and_then(|t| t.text())
                        .is_some_and(|t| t.starts_with("main#app"))
                })
        })
        .unwrap();
    let at = panel.element_rect(line).unwrap();
    let p = Pointer::mouse(at.x + 4.0, at.y + at.h / 2.0);
    panel.input(User::FIRST, Input::PointerMove(p));
    let button = Button::Primary;
    panel.input(User::FIRST, Input::PointerDown { pointer: p, button });
    panel.input(User::FIRST, Input::PointerUp { pointer: p, button });
    r.update(&mut panel);
    assert_eq!(r.selected(), page.element_by_id("app"));
    assert!(panel.selector(line).contains("on"));
    r.inspect(&page);
    r.update(&mut panel);
    assert!(shown(&panel, "main#app"));
}

#[test]
fn a_picked_element_that_goes_is_let_go() {
    let mut page = page();
    let (mut panel, mut r) = panel();
    let title = page.element_by_id("title").unwrap();
    r.select(Some(title));
    r.inspect(&page);
    page.remove(title).unwrap();
    page.update(viewport());
    r.inspect(&page);
    r.update(&mut panel);
    assert_eq!(r.selected(), None);
    assert_eq!(r.highlight(&page), None);
}

use super::*;

const PAGE: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    #p::before { content: "Start " }
    #p::after { content: " (" attr(data-n) ")"; color: red }
    .flagged::before { content: "\2691  "; font-weight: bold }
    .boxed::after { content: ""; display: block; width: 40px; height: 6px; background: #48f }
    .loud::after { color: blue }
    #p.quiet::before { content: none }
</style></head><body>
    <p id="p" data-n="3">body</p>
    <p id="q">plain</p>
</body></html>"#;

/// The texts of the live frame, in layout order.
fn texts(doc: &Document) -> Vec<String> {
    let layout = &doc.current().unwrap().layout;
    layout.texts.iter().map(|t| t.content.text.to_string()).collect()
}

#[test]
fn before_and_after_are_laid_out_around_the_children() {
    let mut doc = Document::from_html("generated.html", PAGE);
    doc.update(viewport());
    assert_eq!(texts(&doc), ["Start body (3)", "plain"]);
    // They're the element's generated boxes, not its children.
    let p = doc.element_by_id("p").unwrap();
    assert_eq!(doc.tree().children(p).count(), 1);
    let [before, after] = doc.tree().generated(p);
    let after = after.unwrap();
    assert_eq!(doc.tree().rendered(p).count(), 3);
    // Styled as the rules for them say, inheriting from the element.
    let styles = &doc.current().unwrap().styles;
    assert_eq!(styles.get(after).unwrap().font_size, 14.0);
    assert_ne!(styles.get(after).unwrap().color, styles.get(p).unwrap().color);
    // A pointer over generated text is over the element.
    let t = &doc.current().unwrap().layout.texts[0];
    assert_eq!(doc.hit_test(t.rect.x + 2.0, t.rect.y + 2.0), Some(p));
    assert!(before.is_some());
}

#[test]
fn generated_boxes_follow_restyles_as_a_fresh_frame_has_them() {
    let mut doc = Document::from_html("generated.html", PAGE);
    doc.update(viewport());
    let (p, q) = (doc.element_by_id("p").unwrap(), doc.element_by_id("q").unwrap());
    // Added, recolored, retexted from an attribute, and taken away, each as a fresh frame has it.
    step(&mut doc, |d| _ = d.set_class(q, "flagged", true));
    assert_eq!(texts(&doc), ["Start body (3)", "\u{2691} plain"]);
    step(&mut doc, |d| _ = d.set_class(p, "loud", true));
    step(&mut doc, |d| _ = d.set_attr(p, "data-n", Some("12")));
    assert_eq!(texts(&doc)[0], "Start body (12)");
    step(&mut doc, |d| _ = d.set_class(p, "quiet", true));
    assert_eq!(texts(&doc)[0], "body (12)");
    step(&mut doc, |d| _ = d.set_class(q, "flagged", false));
    assert_eq!(texts(&doc)[1], "plain");
    // An empty one is a box of its own.
    step(&mut doc, |d| _ = d.set_class(q, "boxed", true));
    let after = doc.tree().generated(q)[1].unwrap();
    let b = doc.current().unwrap().layout.box_of(after).expect("a block box");
    assert_eq!((b.rect.w, b.rect.h), (40.0, 6.0));
    // Removing the element takes its generated boxes with it.
    step(&mut doc, |d| d.remove(p).unwrap());
    assert!(doc.tree().get(after).is_some());
    assert_eq!(doc.tree().generated_owners().count(), 1);
    step(&mut doc, |d| _ = d.set_class(q, "boxed", false));
    assert!(doc.tree().get(after).is_none() && !doc.tree().has_generated());
}

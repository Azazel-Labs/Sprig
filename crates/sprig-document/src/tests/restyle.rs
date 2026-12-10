use super::*;

#[test]
fn examples_check_clean() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "html") {
            let mut doc = Document::open(&path).unwrap();
            let frame = doc.frame(viewport());
            let mut all = doc.diagnostics();
            all.extend(frame.diagnostics);
            assert!(all.is_empty(), "{}", doc.render_diagnostics(&all));
        }
    }
}

#[test]
fn replacing_a_style_sheet_restyles() {
    let mut doc = Document::from_html("p.html", r#"<body><div id="a"></div></body>"#);
    doc.set_stylesheet("live.css", "#a { height: 10px }");
    let h = |doc: &mut Document| {
        let frame = doc.frame(viewport());
        let a = doc
            .tree()
            .descendants(doc.tree().root())
            .find(|&n| doc.selector(n) == "div#a")
            .unwrap();
        frame.layout.box_of(a).unwrap().rect.h
    };
    assert_eq!(h(&mut doc), 10.0);
    doc.set_stylesheet("live.css", "#a { height: 25px; colr: red }");
    assert_eq!(h(&mut doc), 25.0);
    let d = doc.diagnostics();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].code, "unknown-property");
    assert_eq!(d[0].help.as_deref(), Some("did you mean `color`?"));
}

#[test]
fn linked_sheets_cascade_in_the_page_order() {
    // A `<style>` after a link wins over it, one before it loses, as in a browser: links load after the page
    // opens, but their sheets take their place among its blocks.
    let html = r#"<head><style>#a { height: 5px; width: 5px }</style><link rel="stylesheet" href="a.css">
        <style>#a { height: 30px }</style><link rel="stylesheet" href="b.css"></head><body><div id="a"></div></body>"#;
    let mut doc = Document::from_html("p.html", html);
    doc.load_links_with(|href| {
        let css = match href {
            "a.css" => "#a { height: 10px; width: 10px; min-height: 1px }",
            _ => "#a { min-height: 2px }",
        };
        Ok((href.to_string(), css.to_string()))
    });
    let frame = doc.frame(viewport());
    let a = doc
        .tree()
        .descendants(doc.tree().root())
        .find(|&n| doc.selector(n) == "div#a")
        .unwrap();
    let rect = frame.layout.box_of(a).unwrap().rect;
    assert_eq!((rect.w, rect.h), (10.0, 30.0));
    // A host's own sheet still goes last.
    doc.set_stylesheet("host.css", "#a { height: 40px }");
    let frame = doc.frame(viewport());
    assert_eq!(frame.layout.box_of(a).unwrap().rect.h, 40.0);
}

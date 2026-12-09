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

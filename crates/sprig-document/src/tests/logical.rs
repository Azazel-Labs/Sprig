use super::*;

#[test]
fn logical_selectors_follow_ancestor_attributes_states_and_sibling_edits() {
    let mut doc = Document::from_html(
        "logical",
        r#"<body style='margin:0'><style>
        .item { display:block; height:20px; width:60px; color:blue; background:white }
        :not(:is(.off, [disabled])) > .row > :where(.item) { color:red }
        .row:is(:first-child, :last-child) > .item { padding:2px }
        :where(:is(#p, #other):hover) .item { width:90px }
        :not(:not(:active)) .item { background:#ddd }
        .item:where(:not(.off))::before { content:'before '; color:inherit }
        </style><div id='p'><div class='row' id='r1'><span class='item'>one</span></div>
        <div class='row'><span class='item'>two</span></div></div></body>"#,
    );
    let parent = doc.element_by_id("p").unwrap();
    let row = doc.element_by_id("r1").unwrap();
    let mut inserted = None;
    let mut cpu = sprig_paint::cpu::Renderer::new();
    for action in 0..12 {
        let damage = step(&mut doc, |d| match action {
            1 => {
                d.set_attr(parent, "class", Some("off"));
            }
            2 => {
                d.set_attr(parent, "class", None);
            }
            3 => {
                d.set_attr(parent, "disabled", Some(""));
            }
            4 => {
                d.set_attr(parent, "disabled", None);
            }
            5 => {
                d.set_state(parent, ElementState::HOVER, true);
            }
            6 => {
                d.set_state(parent, ElementState::ACTIVE, true);
            }
            7 => {
                d.set_attr(parent, "id", Some("changed"));
            }
            8 => {
                inserted = Some(d.create_element(parent, Some(row), "div", &[("class", "row")]).unwrap());
            }
            9 => {
                d.remove(inserted.take().unwrap()).unwrap();
            }
            10 => {
                d.set_state(parent, ElementState::ACTIVE, false);
            }
            11 => {
                d.set_attr(parent, "id", Some("other"));
            }
            _ => {}
        });
        let frame = doc.current().unwrap().clone();
        let changed = match &damage {
            Damage::Paint(ranges) => Some(ranges.as_slice()),
            Damage::None => Some(&[][..]),
            _ => None,
        };
        let live = cpu.render(&frame.display_list, doc.engine_mut(), changed).clone();
        assert_eq!(live, doc.render(&frame, 1.0), "action {action}");
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    }
}

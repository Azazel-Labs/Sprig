use super::*;

const PAGE: &str = r#"<body style='margin:0'><style>
    #parent { font-size:20px; color:red; width:30vw; padding:4px; border:2px solid currentColor; background:white }
    #child { font-size:10px; width:inherit; color:inherit; border:inherit; padding:inherit; height:24px }
    #child::before { content:'before'; color:inherit; font-size:inherit }
    #parent.changed { font-size:24px; width:20vw; color:blue }
    #child.reset { color:initial; width:initial; border:initial; padding:initial }
    </style><div id='parent'><div id='child'>text</div></div></body>"#;

#[test]
fn css_wide_keywords_match_fresh_frames_after_parent_and_child_edits() {
    let mut doc = Document::from_html("wide", PAGE);
    let parent = doc.element_by_id("parent").unwrap();
    let child = doc.element_by_id("child").unwrap();
    let mut cpu = sprig_paint::cpu::Renderer::new();
    for (p, c) in [("", ""), ("changed", ""), ("changed", "reset"), ("", "reset"), ("", "")] {
        let damage = step(&mut doc, |d| {
            d.set_attr(parent, "class", Some(p));
            d.set_attr(child, "class", Some(c));
        });
        let frame = doc.current().unwrap().clone();
        let changed = match &damage {
            Damage::Paint(ranges) => Some(ranges.as_slice()),
            Damage::None => Some(&[][..]),
            _ => None,
        };
        let live = cpu.render(&frame.display_list, doc.engine_mut(), changed).clone();
        assert_eq!(live, doc.render(&frame, 1.0));
        assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
    }
}

#[test]
fn explicit_inheritance_recomputes_viewport_lengths_on_resize() {
    let mut doc = Document::from_html("wide-resize", PAGE);
    let child = doc.element_by_id("child").unwrap();
    for width in [800.0, 500.0, 1000.0, 800.0] {
        let viewport = Viewport {
            width,
            height: 300.0,
            auto_height: false,
        };
        doc.update(viewport);
        let rect = doc.element_rect(child).unwrap();
        assert!((rect.w - (width * 0.3 + 12.0)).abs() < 0.01, "{width}: {rect:?}");
        let live = doc.current().unwrap().display_list.clone();
        assert_eq!(live, doc.frame(viewport).display_list);
    }
}

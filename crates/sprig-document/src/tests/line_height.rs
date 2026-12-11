use super::*;

#[test]
fn short_line_boxes_keep_their_ink_and_incremental_damage() {
    let mut doc = Document::from_html(
        "short-lines",
        "<body style='margin:0;padding:40px;background:white'><div id='text' style='font:32px/8px sans-serif;color:black'>Hg</div></body>",
    );
    step(&mut doc, |_| {});
    let node = doc.element_by_id("text").unwrap();
    let rect = doc.element_rect(node).unwrap();
    assert!((rect.h - 8.0).abs() < 0.001, "line box height: {}", rect.h);
    let mut cpu = sprig_paint::cpu::Renderer::new();
    for style in [
        "font:32px/8px sans-serif;color:black",
        "font:32px/8px sans-serif;color:red",
        "font:32px/8px sans-serif;color:blue",
    ] {
        let damage = step(&mut doc, |d| {
            d.set_attr(node, "style", Some(style));
        });
        let frame = doc.current().unwrap().clone();
        let changed = match &damage {
            Damage::Paint(ranges) => Some(ranges.as_slice()),
            Damage::None => Some(&[][..]),
            _ => None,
        };
        let incremental = cpu.render(&frame.display_list, doc.engine_mut(), changed).clone();
        let fresh = doc.render(&frame, 1.0);
        assert_eq!(incremental, fresh);
        let ink =
            |y: usize| (40..80).any(|x| fresh.pixels[(y * fresh.width as usize + x) * 4..][..3] != [255, 255, 255]);
        assert!((20..40).any(ink), "ink must be allowed above the line box");
        assert!((48..70).any(ink), "ink must be allowed below the line box");
    }
}

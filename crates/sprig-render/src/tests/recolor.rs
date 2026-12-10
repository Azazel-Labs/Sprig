//! Boxes that only change color, patched in place: what a fresh core draws.

use super::*;

const VIEW: Viewport = Viewport {
    width: 300.0,
    height: 300.0,
    auto_height: false,
};

/// Cards themed and hovered (fills and borders recolored, a border that rounds more or splits its colors,
/// a dashed one, one whose background fades), each frame patched as a fresh core draws it.
#[test]
fn boxes_recolored_patch_as_a_fresh_core_draws() {
    let html = r##"<html id="h"><head><style>
        body { margin: 0; background: white }
        .c { margin: 4px; width: 60px; height: 20px; background: #eee; border: 1px solid #ccc; border-radius: 4px }
        .dark .c { background: #333; border-color: #555 }
        .c.dash { border-style: dashed }
        .c:hover { border-radius: 8px; background: #abc }
        .dark .c.split { border-top-color: red }
        .c.fade { transition: background-color 1s }
    </style></head><body>
        <div class="c" id="a"></div><div class="c dash"></div><div class="c split"></div><div class="c fade"></div>
        <div class="c"></div>
    </body></html>"##;
    let mut doc = Document::from_html("recolor.html", html);
    doc.update(VIEW);
    let mut list = doc.current().unwrap().display_list.clone();
    let mut core = RenderCore::new(8192);
    core.prepare(&list, doc.engine_mut());
    let h = doc.element_by_id("h").unwrap();
    let a = doc.element_by_id("a").unwrap();
    let steps: [&dyn Fn(&mut Document); 4] = [
        &|d| assert!(d.set_class(h, "dark", true)),
        &|d| d.set_hovered(User::FIRST, Some(a)),
        &|d| d.set_hovered(User::FIRST, None),
        &|d| assert!(d.set_class(h, "dark", false)),
    ];
    let mut patched = 0;
    for (k, step) in steps.iter().enumerate() {
        step(&mut doc);
        let Damage::Paint(ranges) = doc.update(VIEW) else {
            panic!("step {k} repaints");
        };
        list.patch_scaled(&doc.current().unwrap().display_list, &ranges, 1.0);
        if core.patch(&list, &ranges, doc.engine_mut()) {
            patched += 1;
        }
        let mut fresh = RenderCore::new(8192);
        fresh.prepare(&list, doc.engine_mut());
        assert_eq!(drawn(&core), drawn(&fresh), "step {k}");
    }
    assert!(patched >= 3, "{patched} of 4 patched");
}

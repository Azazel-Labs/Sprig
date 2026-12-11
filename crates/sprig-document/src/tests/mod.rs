use super::*;

/// Drawing a frame on white, as a browser shows a page: what these tests' pixels expect where nothing's drawn.
trait OnWhite {
    fn render_on_white(&mut self, frame: &Frame, scale: f32) -> Image;
}

impl OnWhite for Document {
    fn render_on_white(&mut self, frame: &Frame, scale: f32) -> Image {
        let mut image = self.render(frame, scale);
        image.over(sprig_style::values::Color::WHITE);
        image
    }
}

mod animation;
mod decor;
mod effect_inputs;
mod flow;
mod generated;
mod geometry;
mod line_height;
mod logical;
mod media;
mod patching;
mod recolor;
mod restyle;
mod scrolling;
mod wide;

fn viewport() -> Viewport {
    Viewport {
        width: 800.0,
        height: 600.0,
        auto_height: true,
    }
}

const LIVE: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    .card { padding: 8px; background: #eee; border: 1px solid #ccc; border-radius: 4px }
    .card:hover { background: #ddf; border-color: #88f }
    .dark .title { color: white }
    .wide { width: 300px }
    .faded { opacity: 0.5 }
    .shadow { box-shadow: 0 2px 4px rgba(0,0,0,0.3) }
</style></head><body>
    <div class="card" id="a"><p class="title" id="t">Hello <b id="b">there</b></p></div>
    <div class="card" id="c"><p id="p">Second</p></div>
</body></html>"#;

/// Applies a change, updates, and checks the live frame against one built from scratch.
fn step(doc: &mut Document, change: impl FnOnce(&mut Document)) -> Damage {
    let before = doc.current().map(|f| f.display_list.clone());
    change(doc);
    let damage = doc.update(viewport());
    let live = doc.current().unwrap().display_list.clone();
    let fresh = doc.frame(viewport()).display_list;
    assert_eq!(live, fresh, "after {damage:?}");
    // A splice says everything that changed: the list before, spliced, is the list now.
    if let (Damage::Splice(edit), Some(mut spliced)) = (&damage, before) {
        spliced.splice_scaled(&live, edit, 1.0);
        assert_eq!(spliced, live, "after {damage:?}");
    }
    damage
}

const LAYOUT: &str = r#"<html><head><style>
    body { margin: 0; font-size: 14px }
    .row { display: flex; gap: 6px }
    .grid { display: grid; grid-template-columns: 1fr 2fr; gap: 4px }
    .big { font-size: 22px }
    .pad { padding: 12px }
    .gone { display: none }
    .flex { display: flex }
    .pre { white-space: pre }
    .center { text-align: center }
    .bold { font-weight: 700 }
    .tall { line-height: 30px }
    .right { justify-content: flex-end; width: 200px }
    .top { align-items: flex-start; height: 40px }
    .spread { justify-content: space-between }
    .col { flex-direction: column }
</style></head><body>
    <p id="p">A paragraph long enough to wrap onto more than one line, with <span id="s">inline</span> text.</p>
    <div class="row" id="row"><span id="r1">one</span><span id="r2">two</span><div id="r3">three</div></div>
    <div class="grid" id="grid"><div id="g1">cell</div><div id="g2">another cell</div> <div id="g3">third</div></div>
    <div id="d"> </div>
    <button id="btn">Save</button>
</body></html>"#;

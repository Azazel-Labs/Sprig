//! Drawing a frame on the CPU, and dumping it as text or JSON.

use super::*;

impl Document {
    /// Draws a frame with the CPU reference renderer at `scale` device pixels per CSS pixel.
    pub fn render(&mut self, frame: &Frame, scale: f32) -> Image {
        if scale == 1.0 {
            sprig_paint::cpu::render(&frame.display_list, &mut self.engine)
        } else {
            sprig_paint::cpu::render(&frame.display_list.scaled(scale), &mut self.engine)
        }
    }

    /// The laid-out tree as indented text: one line per box or text run, with its border box.
    pub fn dump(&self, frame: &Frame) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "page {}x{}", num(frame.layout.size.0), num(frame.layout.size.1));
        for &item in frame.layout.root() {
            self.dump_item(frame, item, 1, &mut out);
        }
        out
    }

    pub(crate) fn dump_item(&self, frame: &Frame, item: Item, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        match item {
            Item::Box(i) => {
                let b = &frame.layout.boxes[i];
                let r = b.rect;
                let _ = writeln!(
                    out,
                    "{pad}{} {},{} {}x{}",
                    self.selector(b.node),
                    num(r.x),
                    num(r.y),
                    num(r.w),
                    num(r.h)
                );
                for &c in frame.layout.children(b) {
                    self.dump_item(frame, c, depth + 1, out);
                }
            }
            Item::Text(i) => {
                let t = &frame.layout.texts[i];
                let r = t.rect;
                let lines = t.paragraph.lines.len();
                let _ = writeln!(
                    out,
                    "{pad}{:?} {},{} {}x{} ({lines} line{})",
                    clip(&t.content.text, 60),
                    num(r.x),
                    num(r.y),
                    num(r.w),
                    num(r.h),
                    if lines == 1 { "" } else { "s" }
                );
            }
        }
    }

    /// The laid-out tree as JSON: `{page: [w, h], boxes: [...]}`, each box `{tag, id, classes, rect,
    /// children}` and each text `{text, rect, lines}`.
    pub fn dump_json(&self, frame: &Frame) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"page\":[{},{}],\"boxes\":[",
            json::number(frame.layout.size.0),
            json::number(frame.layout.size.1)
        );
        for (k, &item) in frame.layout.root().iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            self.json_item(frame, item, &mut out);
        }
        out.push_str("]}");
        out
    }

    pub(crate) fn json_item(&self, frame: &Frame, item: Item, out: &mut String) {
        let rect = |r: Rect| {
            format!(
                "[{},{},{},{}]",
                json::number(r.x),
                json::number(r.y),
                json::number(r.w),
                json::number(r.h)
            )
        };
        match item {
            Item::Box(i) => {
                let b = &frame.layout.boxes[i];
                let e = self.tree.element(b.node);
                let tag = e.map_or("", |e| self.atoms.name(e.tag));
                let id = e
                    .and_then(|e| e.id)
                    .map_or("null".into(), |a| json::string(self.atoms.name(a)));
                let classes: Vec<String> = e
                    .map(|e| e.classes.iter().map(|&c| json::string(self.atoms.name(c))).collect())
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    "{{\"tag\":{},\"id\":{id},\"classes\":[{}],\"rect\":{},\"children\":[",
                    json::string(tag),
                    classes.join(","),
                    rect(b.rect)
                );
                for (k, &c) in frame.layout.children(b).iter().enumerate() {
                    if k > 0 {
                        out.push(',');
                    }
                    self.json_item(frame, c, out);
                }
                out.push_str("]}");
            }
            Item::Text(i) => {
                let t = &frame.layout.texts[i];
                let _ = write!(
                    out,
                    "{{\"text\":{},\"rect\":{},\"lines\":{}}}",
                    json::string(&t.content.text),
                    rect(t.rect),
                    t.paragraph.lines.len()
                );
            }
        }
    }

    /// `tag#id.class` for an element.
    pub fn selector(&self, node: NodeId) -> String {
        match &self.tree.node(node).kind {
            NodeKind::Element(e) => {
                let mut s = self.atoms.name(e.tag).to_string();
                if let Some(id) = e.id {
                    s.push('#');
                    s.push_str(self.atoms.name(id));
                }
                for &c in &e.classes {
                    s.push('.');
                    s.push_str(self.atoms.name(c));
                }
                s
            }
            NodeKind::Text(_) => "#text".into(),
            NodeKind::Document => "#document".into(),
        }
    }
}

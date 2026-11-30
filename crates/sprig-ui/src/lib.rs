//! Sprig, a fast UI system styled with HTML and CSS conventions, built for agents to write.
//!
//! A [`Document`] holds a parsed page, its style sheets and fonts. [`Document::frame`] runs the pipeline,
//! cascade then layout then paint, and returns a [`Frame`]: the computed styles, the boxes and the display
//! list. Every problem along the way is a [`Diagnostic`] with a code, a source span and usually a fix.
//!
//! ```
//! use sprig_ui::{Document, Viewport};
//!
//! let mut doc = Document::from_html("page.html", r#"<body><p style="color: teal">Hello</p></body>"#);
//! assert!(doc.diagnostics().is_empty());
//! let frame = doc.frame(Viewport { width: 320.0, height: 200.0, auto_height: false });
//! let image = doc.render(&frame, 1.0);
//! assert_eq!((image.width, image.height), (320, 200));
//! ```

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub use sprig_dom::{Diagnostic, NodeId, Severity, SourceId, Sources, Span};
pub use sprig_layout::{BoxLayout, Item, LayoutResult, Rect, Viewport};
pub use sprig_paint::cpu::Image;
pub use sprig_paint::{Cmd, DisplayList};
pub use sprig_style::{ComputedStyle, Styles, spec_json};
pub use sprig_text::{FaceInfo, TextEngine};

use sprig_dom::{Atoms, NodeKind, StyleLink, Tree, diag, json};
use sprig_style::{CascadeInput, Origin, RuleIndex, StyleSheet, USER_AGENT_CSS, parse_sheet};

/// A style sheet's name and the diagnostics parsing it produced.
struct SheetInfo {
    name: String,
    diagnostics: Vec<Diagnostic>,
}

/// A page: markup, style sheets and fonts.
pub struct Document {
    sources: Sources,
    atoms: Atoms,
    tree: Tree,
    page: SourceId,
    parse_diagnostics: Vec<Diagnostic>,
    /// The user-agent sheet first, then the page's own `<style>` blocks, then linked and added sheets.
    sheets: Vec<StyleSheet>,
    /// Parallel to `sheets`.
    sheet_info: Vec<SheetInfo>,
    index: Option<RuleIndex>,
    engine: TextEngine,
    /// Linked style sheets not loaded yet (see [`Document::load_links`]).
    pending_links: Vec<StyleLink>,
    linked: Vec<PathBuf>,
}

/// One run of the pipeline.
pub struct Frame {
    pub viewport: Viewport,
    pub styles: Styles,
    pub layout: LayoutResult,
    pub display_list: DisplayList,
    /// Problems found while computing styles (such as undefined custom properties).
    pub diagnostics: Vec<Diagnostic>,
}

impl Document {
    /// Parses a page. `name` is what diagnostics call it.
    pub fn from_html(name: &str, html: &str) -> Document {
        let mut sources = Sources::default();
        let mut atoms = Atoms::default();
        let ua_source = sources.add("<user-agent>", USER_AGENT_CSS);
        let mut ua_diags = Vec::new();
        let ua = parse_sheet(
            USER_AGENT_CSS,
            ua_source,
            0,
            Origin::UserAgent,
            &mut atoms,
            &mut ua_diags,
        );
        debug_assert!(ua_diags.is_empty(), "{ua_diags:?}");

        let page = sources.add(name, html);
        let markup = sprig_dom::parse(page, html, &mut atoms);
        let mut sheets = vec![ua];
        let mut sheet_info = vec![SheetInfo {
            name: "<user-agent>".into(),
            diagnostics: Vec::new(),
        }];
        for (i, block) in markup.style_blocks.iter().enumerate() {
            let mut diagnostics = Vec::new();
            let sheet = parse_sheet(
                &block.text,
                page,
                block.offset,
                Origin::Author,
                &mut atoms,
                &mut diagnostics,
            );
            sheets.push(sheet);
            sheet_info.push(SheetInfo {
                name: format!("{name}#style{i}"),
                diagnostics,
            });
        }
        Document {
            sources,
            atoms,
            tree: markup.tree,
            page,
            parse_diagnostics: markup.diagnostics,
            sheets,
            sheet_info,
            index: None,
            engine: TextEngine::new(),
            pending_links: markup.style_links,
            linked: Vec::new(),
        }
    }

    /// Reads a page from disk, with the style sheets it links to (relative to the page).
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Document> {
        let path = path.as_ref();
        let html = std::fs::read_to_string(path)?;
        let mut doc = Document::from_html(&path.display().to_string(), &html);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        doc.load_links(&dir);
        Ok(doc)
    }

    /// Loads `<link rel="stylesheet">` targets relative to `dir`, reporting the ones that can't be read.
    pub fn load_links(&mut self, dir: &Path) {
        for link in std::mem::take(&mut self.pending_links) {
            let file: PathBuf = dir.join(&link.href);
            self.linked.push(file.clone());
            match std::fs::read_to_string(&file) {
                Ok(css) => self.set_stylesheet(&file.display().to_string(), &css),
                Err(e) => self.parse_diagnostics.push(Diagnostic::error(
                    "missing-stylesheet",
                    self.page,
                    link.span,
                    format!("can't read the style sheet `{}`: {e}", link.href),
                )),
            }
        }
    }

    /// Adds an author style sheet, or replaces the one already added under `name`: the way to live-update
    /// styles.
    pub fn set_stylesheet(&mut self, name: &str, css: &str) {
        let source = self.sources.add(name, css);
        let mut diagnostics = Vec::new();
        let sheet = parse_sheet(css, source, 0, Origin::Author, &mut self.atoms, &mut diagnostics);
        let info = SheetInfo {
            name: name.into(),
            diagnostics,
        };
        match self.sheet_info.iter().position(|s| s.name == name) {
            Some(i) => {
                self.sheets[i] = sheet;
                self.sheet_info[i] = info;
            }
            None => {
                self.sheets.push(sheet);
                self.sheet_info.push(info);
            }
        }
        self.index = None;
    }

    /// The style sheet files the page links to, whether or not they could be read: what a live host watches,
    /// along with the page.
    pub fn linked_files(&self) -> &[PathBuf] {
        &self.linked
    }

    /// Adds a font face for `font-family: <family>`.
    pub fn add_font(&mut self, family: &str, data: Vec<u8>, info: FaceInfo) -> bool {
        self.engine.add_face(family, data, info).is_some()
    }

    /// The fonts and shaper, for a GPU renderer to rasterize glyphs with.
    pub fn engine_mut(&mut self) -> &mut TextEngine {
        &mut self.engine
    }

    /// Problems in the markup and style sheets.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut all = self.parse_diagnostics.clone();
        for s in &self.sheet_info {
            all.extend(s.diagnostics.iter().cloned());
        }
        all
    }

    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub fn atoms(&self) -> &Atoms {
        &self.atoms
    }

    /// Diagnostics as compiler-style text.
    pub fn render_diagnostics(&self, diagnostics: &[Diagnostic]) -> String {
        diag::render_text(diagnostics, &self.sources)
    }

    /// Diagnostics as JSON.
    pub fn render_diagnostics_json(&self, diagnostics: &[Diagnostic]) -> String {
        diag::render_json(diagnostics, &self.sources)
    }

    /// Computes styles, lays out and paints.
    pub fn frame(&mut self, viewport: Viewport) -> Frame {
        let sheets = &self.sheets;
        let index = self.index.get_or_insert_with(|| RuleIndex::new(sheets));
        let mut diagnostics = Vec::new();
        let styles = sprig_style::compute(
            CascadeInput {
                tree: &self.tree,
                atoms: &mut self.atoms,
                sheets,
                index,
                source: self.page,
                viewport: (viewport.width, viewport.height),
            },
            &mut diagnostics,
        );
        let layout = sprig_layout::layout(&self.tree, &self.atoms, &styles, &mut self.engine, viewport);
        let display_list = sprig_paint::build(
            &self.tree,
            &self.atoms,
            &styles,
            &layout,
            &self.engine,
            (viewport.width, viewport.height),
        );
        Frame {
            viewport,
            styles,
            layout,
            display_list,
            diagnostics,
        }
    }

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
        for &item in &frame.layout.root {
            self.dump_item(frame, item, 1, &mut out);
        }
        out
    }

    fn dump_item(&self, frame: &Frame, item: Item, depth: usize, out: &mut String) {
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
                for &c in &b.children {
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
                    clip(&t.text, 60),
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
        for (k, &item) in frame.layout.root.iter().enumerate() {
            if k > 0 {
                out.push(',');
            }
            self.json_item(frame, item, &mut out);
        }
        out.push_str("]}");
        out
    }

    fn json_item(&self, frame: &Frame, item: Item, out: &mut String) {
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
                for (k, &c) in b.children.iter().enumerate() {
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
                    json::string(&t.text),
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

fn num(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Viewport {
        Viewport {
            width: 800.0,
            height: 600.0,
            auto_height: true,
        }
    }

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
    fn dump_lists_boxes_and_text() {
        let mut doc = Document::from_html("p.html", r#"<body style="margin: 0"><p class="x">Hi</p></body>"#);
        let frame = doc.frame(viewport());
        let text = doc.dump(&frame);
        assert!(text.contains("p.x 0,16 800x"), "{text}");
        assert!(text.contains("\"Hi\""), "{text}");
        assert!(
            doc.dump_json(&frame)
                .contains("\"tag\":\"p\",\"id\":null,\"classes\":[\"x\"]")
        );
    }
}

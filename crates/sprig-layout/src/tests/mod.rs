use super::*;
use sprig_dom::{Diagnostic, SourceId, parse};
use sprig_style::{CascadeInput, Origin, RuleIndex, USER_AGENT_CSS, compute, parse_sheet};

mod boxes;
mod fast;
mod inline_boxes;
mod inline_edges;
mod lanes;
mod leaves;
mod pages;
mod updates;
mod vertical_align;

struct Page {
    tree: Tree,
    atoms: Atoms,
    result: LayoutResult,
}

fn page(html: &str, css: &str, viewport: Viewport) -> Page {
    let mut atoms = Atoms::default();
    let html = format!("<html><body>{html}</body></html>");
    let m = parse(SourceId(0), &html, &mut atoms);
    let mut diags: Vec<Diagnostic> = m.diagnostics.clone();
    let ua = parse_sheet(
        USER_AGENT_CSS,
        SourceId(1),
        0,
        Origin::UserAgent,
        &mut atoms,
        &mut diags,
    );
    let author = parse_sheet(css, SourceId(2), 0, Origin::Author, &mut atoms, &mut diags);
    let sheets = vec![ua, author];
    let index = RuleIndex::new(&sheets);
    let styles = compute(
        CascadeInput {
            tree: &m.tree,
            atoms: &mut atoms,
            sheets: &sheets,
            index: &index,
            source: SourceId(0),
            viewport: (viewport.width, viewport.height),
        },
        &mut diags,
    );
    assert!(diags.is_empty(), "{diags:?}");
    let mut engine = TextEngine::new();
    let result = layout(&m.tree, &atoms, &styles, &mut engine, viewport);
    Page {
        tree: m.tree,
        atoms,
        result,
    }
}

fn fixed(w: f32, h: f32) -> Viewport {
    Viewport {
        width: w,
        height: h,
        auto_height: false,
    }
}

impl Page {
    fn by_id(&self, id: &str) -> &BoxLayout {
        let a = self.atoms.get(id).unwrap();
        let n = self
            .tree
            .descendants(self.tree.root())
            .find(|&n| self.tree.element(n).is_some_and(|e| e.id == Some(a)))
            .unwrap();
        self.result.box_of(n).unwrap()
    }
}

impl Page {
    /// The ids of the boxes among `items`, in paint order.
    fn ids(&self, items: &[Item]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|&i| match i {
                Item::Box(b) => self.tree.element(self.result.boxes[b].node)?.id,
                Item::Text(_) => None,
            })
            .map(|a| self.atoms.name(a))
            .collect()
    }
}

/// Lays a page out twice with one engine: as a [`Layouter`] does, and with flex rows of text laid out as
/// flex containers.
fn fast_and_plain(html: &str, css: &str, viewport: Viewport, engine: &mut TextEngine) -> [LayoutResult; 2] {
    let (tree, atoms, styles) = styled(html, css, viewport);
    [false, true].map(|plain_flex| {
        let mut l = Layouter {
            plain_flex,
            ..Default::default()
        };
        l.layout(&tree, &atoms, &styles, engine, viewport, None)
    })
}

/// A page in `body`, styled.
fn styled(html: &str, css: &str, viewport: Viewport) -> (Tree, Atoms, Styles) {
    let mut atoms = Atoms::default();
    let html = format!("<html><body>{html}</body></html>");
    let m = parse(SourceId(0), &html, &mut atoms);
    let mut diags: Vec<Diagnostic> = m.diagnostics.clone();
    let ua = parse_sheet(
        USER_AGENT_CSS,
        SourceId(1),
        0,
        Origin::UserAgent,
        &mut atoms,
        &mut diags,
    );
    let author = parse_sheet(css, SourceId(2), 0, Origin::Author, &mut atoms, &mut diags);
    let sheets = vec![ua, author];
    let index = RuleIndex::new(&sheets);
    let styles = compute(
        CascadeInput {
            tree: &m.tree,
            atoms: &mut atoms,
            sheets: &sheets,
            index: &index,
            source: SourceId(0),
            viewport: (viewport.width, viewport.height),
        },
        &mut diags,
    );
    assert!(diags.is_empty(), "{diags:?}");
    (m.tree, atoms, styles)
}

fn assert_same_layout(a: &LayoutResult, b: &LayoutResult, what: &str) {
    let close = |x: f32, y: f32| (x - y).abs() < 1e-3;
    let rect = |x: Rect, y: Rect| close(x.x, y.x) && close(x.y, y.y) && close(x.w, y.w) && close(x.h, y.h);
    assert_eq!(a.size, b.size, "{what}: page size");
    assert_eq!(a.root(), b.root(), "{what}");
    assert_eq!(a.boxes.len(), b.boxes.len(), "{what}: boxes");
    assert_eq!(a.texts.len(), b.texts.len(), "{what}: texts");
    // Every box and text that differs, to find the one that started it.
    let mut bad = String::new();
    for (x, y) in a.boxes.iter().zip(&b.boxes) {
        if !rect(x.rect, y.rect) {
            bad += &format!(
                "
  box {:?}: {:?} vs {:?}",
                x.node, x.rect, y.rect
            );
        }
    }
    for (x, y) in a.texts.iter().zip(&b.texts) {
        if !rect(x.rect, y.rect) {
            bad += &format!(
                "
  {:?}: {:?} vs {:?}",
                x.content.text, x.rect, y.rect
            );
        }
    }
    assert!(bad.is_empty(), "{what}:{bad}");
    for (x, y) in a.boxes.iter().zip(&b.boxes) {
        assert_eq!(x.node, y.node, "{what}");
        assert_eq!((x.border, x.padding), (y.border, y.padding), "{what}");
        assert_eq!(a.children(x), b.children(y), "{what}");
    }
    for (x, y) in a.texts.iter().zip(&b.texts) {
        let label = &x.content.text;
        assert_eq!(x.owner, y.owner, "{what}");
        assert_eq!(
            x.paragraph.lines.len(),
            y.paragraph.lines.len(),
            "{what}: {label:?} lines"
        );
        for (lx, ly) in x.paragraph.lines.iter().zip(&y.paragraph.lines) {
            assert_eq!(lx.glyphs, ly.glyphs, "{what}: {label:?} line breaks");
            assert!(
                close(x.shift(lx) + lx.x, y.shift(ly) + ly.x),
                "{what}: {label:?} line x"
            );
        }
    }
}

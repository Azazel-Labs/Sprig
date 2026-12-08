//! Lists too long to keep a row for every item: a screenful of rows, reused as the list scrolls.

use std::fmt::Write as _;

use sprig_dom::NodeKind;

use crate::{Document, NodeId};

/// One of the rows a [`VirtualList`] keeps: an element made from the template, and its text nodes.
#[derive(Clone, Debug)]
pub struct Row {
    pub node: NodeId,
    /// Its text nodes that aren't only whitespace, in document order: the same in every row, as in the
    /// template.
    pub texts: Vec<NodeId>,
}

/// Why a [`VirtualList`] couldn't be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualListError {
    /// The document has no live frame to measure from: call [`Document::update`] first.
    NoFrame,
    /// The element isn't a scroll container (`overflow: scroll` or `auto`) in the live frame.
    NotScrolling,
    /// The scroll container has no element child to make rows from, or more than one.
    NoTemplate,
    /// The template isn't laid out, or is no taller than nothing.
    EmptyTemplate,
}

impl std::fmt::Display for VirtualListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            VirtualListError::NoFrame => "the document has no live frame yet: update it first",
            VirtualListError::NotScrolling => "the element isn't a scroll container",
            VirtualListError::NoTemplate => "the scroll container needs exactly one element child, the row template",
            VirtualListError::EmptyTemplate => "the row template isn't laid out, or has no height",
        })
    }
}

impl std::error::Error for VirtualListError {}

/// A list of any number of items in a scroll container, with only as many rows as fit in view, and one more.
/// Each row is a copy of the container's one element child, the template, placed with a transform at its item's
/// position. As the list scrolls, a row that leaves the view is moved to the other end and shows the item that
/// came into view, so a scroll that crosses a row rewrites one row, however long the list is.
///
/// Every row is as tall as the template's border box: give rows their spacing with padding, not margins. The
/// template's own inline style is kept; the list adds `position`, the insets, `box-sizing`, `height` and, for a
/// row with no item, `visibility` to it, and places it with [`Document::set_translate`], so moving a row
/// restyles nothing. The rows move into one more child of the
/// container, a block as wide as it and as tall as the whole list, which gives it its scroll range and is the
/// rows' containing block. A row of a set height is laid out on its own when what it shows changes, however
/// much else the page holds.
///
/// Call [`VirtualList::sync`] before each [`Document::update`]: it binds the rows that show a new item, through
/// a callback that fills them in (most often with [`Document::set_text`] on [`Row::texts`]).
#[derive(Debug)]
pub struct VirtualList {
    scroller: NodeId,
    spacer: NodeId,
    /// The template's own `style` attribute.
    template_style: String,
    rows: Vec<Row>,
    /// The item each row shows, parallel to `rows`; `None` when it shows none (hidden), and `Some(usize::MAX)`
    /// before it's first placed.
    shows: Vec<Option<usize>>,
    /// Rows to bind again even if they show the same item.
    stale: Vec<bool>,
    count: usize,
    /// How many items the spacer was last sized for.
    sized: usize,
    /// Which row shows item `i`: row `(i + base) % rows`. Items inserted or removed before the view turn it, so
    /// the rows in view keep the items they show.
    base: usize,
    row_height: f32,
    /// A row's `style` attribute, written again for each row placed.
    style: String,
}

/// What a row shows once its item is removed: no item, though the row stays visible until it's bound again.
const GONE: usize = usize::MAX - 1;

impl VirtualList {
    /// Makes a list of `count` items in scroll container `scroller`, measuring its one element child, the row
    /// template, in the live frame. The rows are bound at the first [`VirtualList::sync`]; the next update runs
    /// the whole pipeline, since the list adds nodes.
    pub fn new(doc: &mut Document, scroller: NodeId, count: usize) -> Result<VirtualList, VirtualListError> {
        let frame = doc.current().ok_or(VirtualListError::NoFrame)?;
        doc.scroll_range(scroller).ok_or(VirtualListError::NotScrolling)?;
        let tree = doc.tree();
        let mut elements = tree.children(scroller).filter(|&n| tree.element(n).is_some());
        let template = match (elements.next(), elements.next()) {
            (Some(t), None) => t,
            _ => return Err(VirtualListError::NoTemplate),
        };
        let row_height = frame
            .layout
            .box_of(template)
            .map(|b| b.rect.h)
            .filter(|&h| h > 0.0)
            .ok_or(VirtualListError::EmptyTemplate)?;
        let template_style = doc.attr(template, "style").unwrap_or("").trim().to_owned();
        let texts = texts_of(doc, template);
        let spacer = doc.append_element(scroller, "div");
        doc.tree.detach(template);
        doc.tree.append(spacer, template);
        let mut list = VirtualList {
            scroller,
            spacer,
            template_style,
            rows: vec![Row { node: template, texts }],
            shows: vec![Some(usize::MAX)],
            stale: vec![false],
            count,
            sized: count,
            base: 0,
            row_height,
            style: String::new(),
        };
        list.size_spacer(doc);
        list.grow(doc);
        Ok(list)
    }

    /// How many items the list has.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The height of every row.
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    /// The scroll container.
    pub fn scroller(&self) -> NodeId {
        self.scroller
    }

    /// The rows it keeps, in no particular order.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Changes how many items the list has. Rows past the new end are hidden at the next sync; rows that still
    /// show an item keep it (see [`VirtualList::refresh`] for items whose data changed).
    pub fn set_count(&mut self, doc: &mut Document, count: usize) {
        self.count = count;
        if count != self.sized {
            self.size_spacer(doc);
        }
    }

    /// Inserts `n` items before item `at` (or at the end, past it): the rows showing items from `at` on keep them,
    /// moved down, and items inserted above the view move the view's rows with them, so the next sync binds only
    /// the rows that show an item they didn't. A feed that takes a new item at the top rebinds one row.
    pub fn insert(&mut self, doc: &mut Document, at: usize, n: usize) {
        let at = at.min(self.count);
        if n == 0 {
            return;
        }
        let first = self.first(doc);
        for r in 0..self.rows.len() {
            if let Some(i) = self.shows[r].filter(|&i| i >= at && i < self.count) {
                self.place(doc, r, Some(i + n));
            }
        }
        self.count += n;
        if at <= first {
            let rows = self.rows.len();
            self.base = (self.base + rows - n % rows) % rows;
        }
    }

    /// Removes `n` items from item `at` on (as many as there are): the rows showing items past them keep them,
    /// moved up, and items removed above the view move the view's rows with them, as [`VirtualList::insert`]
    /// does.
    pub fn remove(&mut self, doc: &mut Document, at: usize, n: usize) {
        let end = at.saturating_add(n).min(self.count);
        if at >= end {
            return;
        }
        let gone = end - at;
        let first = self.first(doc);
        for r in 0..self.rows.len() {
            match self.shows[r] {
                Some(i) if i >= at && i < end => self.shows[r] = Some(GONE),
                Some(i) if i >= end && i < self.count => self.place(doc, r, Some(i - gone)),
                _ => {}
            }
        }
        self.count -= gone;
        if end <= first {
            self.base = (self.base + gone) % self.rows.len();
        }
    }

    /// The first item in view, as the next sync places it.
    fn first(&self, doc: &Document) -> usize {
        let offset = doc.scroll_offset(self.scroller).1.max(0.0);
        ((offset / self.row_height) as usize).min(self.count.saturating_sub(self.rows.len()))
    }

    /// Binds every row again at the next sync: the items' data changed.
    pub fn refresh(&mut self) {
        self.stale.fill(true);
    }

    /// Binds the row showing `item` again at the next sync, if one does.
    pub fn refresh_item(&mut self, item: usize) {
        if let Some(r) = self.shows.iter().position(|&s| s == Some(item)) {
            self.stale[r] = true;
        }
    }

    /// The row showing `item`, if one does.
    pub fn row_of(&self, item: usize) -> Option<&Row> {
        let r = self.shows.iter().position(|&s| s == Some(item))?;
        Some(&self.rows[r])
    }

    /// The item shown by the row that holds `node` (or is it): what a hit test in the list landed on.
    pub fn item_at(&self, doc: &Document, node: NodeId) -> Option<usize> {
        let tree = doc.tree();
        tree.get(node)?;
        std::iter::once(node)
            .chain(tree.ancestors(node))
            .take_while(|&n| n != self.scroller)
            .find_map(|n| self.rows.iter().position(|r| r.node == n))
            .and_then(|r| self.shows[r])
            .filter(|&i| i < self.count)
    }

    /// Scrolls so that `item` is at the top of the view, as far as the list can scroll.
    pub fn scroll_to_item(&self, doc: &mut Document, item: usize) -> bool {
        let x = doc.scroll_offset(self.scroller).0;
        doc.scroll_to(self.scroller, (x, item.min(self.count) as f32 * self.row_height))
    }

    /// Places the rows for the scroll container's offset, adding rows when its view grew taller, and calls
    /// `bind` for each row that shows a different item (or one refreshed). Returns whether any row changed.
    pub fn sync(&mut self, doc: &mut Document, mut bind: impl FnMut(&mut Document, &Row, usize)) -> bool {
        if self.sized != self.count {
            self.size_spacer(doc);
        }
        self.grow(doc);
        let n = self.rows.len();
        let first = self.first(doc);
        let mut changed = false;
        for r in 0..n {
            // Row `r` shows the item in view that's `r - base` modulo the number of rows, so a row that scrolls
            // out of view at one end comes back at the other, and the rest stay put.
            let slot = (r + n - self.base % n) % n;
            let item = first + (slot + n - first % n) % n;
            let shows = (item < self.count).then_some(item);
            if self.shows[r] != shows {
                self.place(doc, r, shows);
                changed = true;
            } else if !self.stale[r] {
                continue;
            }
            self.stale[r] = false;
            if let Some(item) = shows {
                bind(doc, &self.rows[r], item);
                changed = true;
            }
        }
        changed
    }

    /// Adds rows until there are enough to fill the scroll container's view with one to spare, or one for
    /// every item.
    fn grow(&mut self, doc: &mut Document) {
        let Some(view) = doc
            .current()
            .and_then(|f| f.layout.box_of(self.scroller))
            .map(|b| b.padding_box().h)
        else {
            return;
        };
        let want = ((view / self.row_height).ceil() as usize + 1).min(self.count).max(1);
        let template = self.rows[0].node;
        while self.rows.len() < want {
            let node = doc.append_clone(self.spacer, template);
            let texts = texts_of(doc, node);
            self.rows.push(Row { node, texts });
            self.shows.push(Some(usize::MAX));
            self.stale.push(false);
        }
    }

    /// Moves row `r` to `item`'s place, or hides it.
    fn place(&mut self, doc: &mut Document, r: usize, item: Option<usize>) {
        let node = self.rows[r].node;
        doc.set_translate(node, Some((0.0, item.unwrap_or(0) as f32 * self.row_height)));
        // Its style changes only when it's first placed, or shown or hidden.
        let was = self.shows[r];
        self.shows[r] = item;
        if was.is_some_and(|w| w != usize::MAX) == item.is_some() {
            return;
        }
        self.style.clear();
        if !self.template_style.is_empty() {
            self.style.push_str(&self.template_style);
            if !self.template_style.ends_with(';') {
                self.style.push(';');
            }
        }
        let h = self.row_height;
        let _ = write!(
            self.style,
            "position:absolute;top:0;left:0;right:0;box-sizing:border-box;height:{h}px"
        );
        if item.is_none() {
            self.style.push_str(";visibility:hidden");
        }
        doc.set_attr(node, "style", Some(&self.style));
    }

    /// Makes the spacer, which holds the rows, as tall as every row together.
    fn size_spacer(&mut self, doc: &mut Document) {
        self.style.clear();
        self.sized = self.count;
        let h = self.count as f32 * self.row_height;
        let _ = write!(
            self.style,
            "display:block;position:relative;width:100%;height:{h}px;flex-shrink:0"
        );
        doc.set_attr(self.spacer, "style", Some(&self.style));
    }
}

/// A row's text nodes that aren't only whitespace, in document order.
fn texts_of(doc: &Document, row: NodeId) -> Vec<NodeId> {
    let tree = doc.tree();
    tree.descendants(row)
        .filter(|&n| matches!(&tree.node(n).kind, NodeKind::Text(t) if !t.trim().is_empty()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Damage, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 400.0,
            height: 300.0,
            auto_height: false,
        }
    }

    const HTML: &str = r#"<html><head><style>
        body { margin: 0; font-size: 12px }
        #list { height: 100px; overflow-y: scroll; background: #eee; margin: 10px 30px 0 20px; padding: 0 5px }
        .row { display: flex; justify-content: space-between; padding: 4px 8px; border-bottom: 1px solid #ccc }
        .row.odd { background: #fafafa }
    </style></head><body><div id="list">
        <div class="row" style="color: #333"><span>label</span><span>value</span></div>
    </div></body></html>"#;

    fn bind(doc: &mut Document, row: &Row, item: usize) {
        doc.set_text(row.texts[0], &format!("Item {item}"));
        doc.set_text(row.texts[1], &format!("{}", item * 7));
        doc.set_class(row.node, "odd", item % 2 == 1);
    }

    /// Syncs, updates, and checks the live frame against one made from scratch.
    fn step(doc: &mut Document, list: &mut VirtualList) -> Damage {
        list.sync(doc, bind);
        let damage = doc.update(viewport());
        let live = doc.current().unwrap().display_list.clone();
        let fresh = doc.frame(viewport()).display_list;
        assert_eq!(live, fresh, "after {damage:?}");
        damage
    }

    fn text(doc: &Document, node: NodeId) -> &str {
        doc.tree().node(node).text().unwrap()
    }

    /// A list keeps a screenful of rows however long it is, rewrites only the rows a scroll brings into view,
    /// and matches a frame made from scratch at every step.
    #[test]
    fn a_long_list_keeps_a_screenful_of_rows() {
        let mut doc = Document::from_html("list.html", HTML);
        let scroller = doc.element_by_id("list").unwrap();
        assert_eq!(
            VirtualList::new(&mut doc, scroller, 1).unwrap_err(),
            VirtualListError::NoFrame
        );
        doc.update(viewport());
        let mut list = VirtualList::new(&mut doc, scroller, 1_000_000).unwrap();
        let h = list.row_height();
        assert!(h > 12.0, "{h}");
        let rows = list.rows().len();
        assert_eq!(rows, (100.0 / h).ceil() as usize + 1);
        assert_eq!(step(&mut doc, &mut list), Damage::Full);
        assert_eq!(text(&doc, list.row_of(0).unwrap().texts[0]), "Item 0");
        assert_eq!(doc.scroll_range(scroller).unwrap().1, 1_000_000.0 * h - 100.0);
        // Rows are in the list, as wide as what it holds.
        let layout = &doc.current().unwrap().layout;
        let content = layout.box_of(scroller).unwrap().content_box();
        let row = layout.box_of(list.row_of(0).unwrap().node).unwrap().rect;
        assert_eq!((row.x, row.y, row.w, row.h), (content.x, content.y, content.w, h));

        // A scroll within a row moves nothing but the content.
        doc.scroll_by(scroller, (0.0, h / 2.0));
        assert!(!list.sync(&mut doc, bind));
        assert!(matches!(step(&mut doc, &mut list), Damage::Paint(_) | Damage::None));

        // A scroll past a row moves that one row to the other end.
        doc.scroll_by(scroller, (0.0, h));
        let mut bound = Vec::new();
        list.sync(&mut doc, |doc, row, item| {
            bound.push(item);
            bind(doc, row, item)
        });
        assert_eq!(bound, [rows]);
        assert!(matches!(step(&mut doc, &mut list), Damage::Paint(_)));
        assert_eq!(list.rows().len(), rows);

        // A jump binds every row.
        assert!(list.scroll_to_item(&mut doc, 500_000));
        step(&mut doc, &mut list);
        let top = doc.hit_test(40.0, 12.0).unwrap();
        assert_eq!(list.item_at(&doc, top), Some(500_000));
        assert_eq!(text(&doc, list.row_of(500_001).unwrap().texts[0]), "Item 500001");

        // Data that changed binds again.
        list.refresh_item(500_001);
        let mut bound = Vec::new();
        list.sync(&mut doc, |_, _, item| bound.push(item));
        assert_eq!(bound, [500_001]);
        list.refresh();
        step(&mut doc, &mut list);

        // Fewer items than rows hide the rest; more bring them back.
        list.set_count(&mut doc, 3);
        step(&mut doc, &mut list);
        assert_eq!(doc.scroll_offset(scroller), (0.0, 0.0));
        assert!(list.row_of(3).is_none());
        assert_eq!(text(&doc, list.row_of(2).unwrap().texts[0]), "Item 2");
        list.set_count(&mut doc, 1_000);
        step(&mut doc, &mut list);
        assert!(list.row_of(rows - 1).is_some());
    }

    /// A list grows rows when its view grows taller, and starts with one row (hidden) when it has no items.
    #[test]
    fn rows_grow_with_the_view() {
        let mut doc = Document::from_html("list.html", HTML);
        doc.update(viewport());
        let scroller = doc.element_by_id("list").unwrap();
        let mut list = VirtualList::new(&mut doc, scroller, 0).unwrap();
        assert_eq!(list.rows().len(), 1);
        step(&mut doc, &mut list);
        assert!(list.row_of(0).is_none());
        list.set_count(&mut doc, 100);
        step(&mut doc, &mut list);
        let rows = list.rows().len();
        assert!(rows > 1);
        doc.set_attr(scroller, "style", Some("height: 200px"));
        step(&mut doc, &mut list);
        assert_eq!(step(&mut doc, &mut list), Damage::Full);
        assert!(list.rows().len() > rows);
        assert_eq!(
            text(&doc, list.row_of(list.rows().len() - 1).unwrap().texts[0]),
            format!("Item {}", list.rows().len() - 1)
        );
    }

    /// On a page of automatic height, rows that scroll into view are bound and repainted in place, as on a page
    /// of a set height, and every frame matches one made from scratch.
    #[test]
    fn rows_scroll_in_place_on_an_automatic_page() {
        let vp = Viewport {
            auto_height: true,
            ..viewport()
        };
        let mut doc = Document::from_html("list.html", HTML);
        doc.update(vp);
        let scroller = doc.element_by_id("list").unwrap();
        let mut list = VirtualList::new(&mut doc, scroller, 1_000).unwrap();
        let h = list.row_height();
        let texts = |doc: &mut Document, row: &Row, item: usize| {
            doc.set_text(row.texts[0], &format!("Item {item}"));
            doc.set_text(row.texts[1], &format!("{}", item * 7));
        };
        list.sync(&mut doc, texts);
        doc.update(vp);
        for k in 1..=12 {
            // Values of every width, so rows' texts move inside them.
            doc.scroll_to(scroller, (0.0, k as f32 * h * 1.5));
            assert!(list.sync(&mut doc, texts));
            let damage = doc.update(vp);
            assert!(matches!(damage, Damage::Paint(_)), "{k}: {damage:?}");
            let live = doc.current().unwrap().display_list.clone();
            let fresh = doc.frame(vp).display_list;
            assert_eq!(live, fresh, "{k}");
            let kept = doc.scroll_ranges.iter().find(|(n, _)| *n == scroller).map(|&(_, r)| r);
            assert_eq!(kept, doc.scroll_range(scroller), "{k}");
        }
        // How far the list scrolls was taken in from the rows laid out again, after the first.
        let updates = doc.extents.iter().find(|e| e.node == scroller).unwrap().updates;
        assert!(updates >= 10, "{updates}");
    }

    /// Items inserted and removed keep the rows that show them, moved: a new item at the top binds one row, and
    /// every row shows its item's data after inserts and removes anywhere, matching a frame made from scratch.
    #[test]
    fn inserts_and_removes_keep_rows_bound() {
        let mut doc = Document::from_html("list.html", HTML);
        doc.update(viewport());
        let scroller = doc.element_by_id("list").unwrap();
        // Each item's data is an id, kept in a model the list follows.
        let mut ids: Vec<usize> = (0..50).collect();
        let mut next = ids.len();
        let mut list = VirtualList::new(&mut doc, scroller, ids.len()).unwrap();
        let rows = list.rows().len();
        let mut bound = Vec::new();
        let sync = |doc: &mut Document, list: &mut VirtualList, ids: &[usize], bound: &mut Vec<usize>| {
            bound.clear();
            list.sync(doc, |doc, row, item| {
                bound.push(item);
                doc.set_text(row.texts[0], &format!("Id {}", ids[item]));
            });
            let damage = doc.update(viewport());
            let live = doc.current().unwrap().display_list.clone();
            assert_eq!(live, doc.frame(viewport()).display_list);
            assert_eq!(
                doc.scroll_range(scroller).unwrap().1,
                ids.len() as f32 * list.row_height() - 100.0
            );
            let first = list.first(doc);
            for (item, id) in ids.iter().enumerate().skip(first).take(rows) {
                let row = list.row_of(item).unwrap_or_else(|| panic!("item {item} has a row"));
                assert_eq!(text(doc, row.texts[0]), format!("Id {id}"), "item {item}");
                let y = doc.translate(row.node).unwrap().1;
                assert_eq!(y, item as f32 * list.row_height(), "item {item}");
            }
            damage
        };
        sync(&mut doc, &mut list, &ids, &mut bound);

        // A feed: the oldest item leaves the end and a new one comes in at the top, binding one row.
        for _ in 0..rows + 3 {
            list.remove(&mut doc, ids.len() - 1, 1);
            ids.pop();
            list.insert(&mut doc, 0, 1);
            ids.insert(0, next);
            next += 1;
            let damage = sync(&mut doc, &mut list, &ids, &mut bound);
            assert_eq!(bound, [0]);
            assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
        }

        // Scrolled down, items inserted and removed above the view keep its rows.
        doc.scroll_to(scroller, (0.0, 10.0 * list.row_height()));
        sync(&mut doc, &mut list, &ids, &mut bound);
        list.insert(&mut doc, 2, 3);
        ids.splice(2..2, [next, next + 1, next + 2]);
        next += 3;
        sync(&mut doc, &mut list, &ids, &mut bound);
        assert!(bound.len() <= 3, "{bound:?}");
        list.remove(&mut doc, 0, 2);
        ids.drain(0..2);
        sync(&mut doc, &mut list, &ids, &mut bound);
        assert!(bound.len() <= 2, "{bound:?}");

        // In the view and past its end, and more than there are.
        list.insert(&mut doc, 12, 2);
        ids.splice(12..12, [next, next + 1]);
        next += 2;
        sync(&mut doc, &mut list, &ids, &mut bound);
        list.remove(&mut doc, 11, 3);
        ids.drain(11..14);
        sync(&mut doc, &mut list, &ids, &mut bound);
        list.insert(&mut doc, usize::MAX, 1);
        ids.push(next);
        sync(&mut doc, &mut list, &ids, &mut bound);
        list.remove(&mut doc, 20, usize::MAX);
        ids.truncate(20);
        sync(&mut doc, &mut list, &ids, &mut bound);
        list.remove(&mut doc, 0, 0);
        list.insert(&mut doc, 0, 0);
        sync(&mut doc, &mut list, &ids, &mut bound);
        assert!(bound.is_empty(), "{bound:?}");
    }

    #[test]
    fn needs_a_scroller_with_one_template() {
        let mut doc = Document::from_html(
            "bad.html",
            r#"<body><div id="plain"><p>a</p></div><div id="two" style="overflow-y: scroll; height: 50px"><p>a</p><p>b</p></div></body>"#,
        );
        doc.update(viewport());
        let plain = doc.element_by_id("plain").unwrap();
        let two = doc.element_by_id("two").unwrap();
        assert_eq!(
            VirtualList::new(&mut doc, plain, 5).unwrap_err(),
            VirtualListError::NotScrolling
        );
        assert_eq!(
            VirtualList::new(&mut doc, two, 5).unwrap_err(),
            VirtualListError::NoTemplate
        );
    }
}

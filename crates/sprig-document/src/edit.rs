//! Adding, moving and removing elements: the page's structure, changed after it's read.

use sprig_dom::{Atom, Atoms, Attr, Diagnostic, Element, NodeId, NodeKind, Span};

use crate::{Document, find_lotties, has_svg};

/// `name`'s atom, lowercased first when it has an uppercase letter (names are lowercase, as markup makes them).
fn intern_lowercase(atoms: &mut Atoms, name: &str) -> Atom {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        atoms.intern(&name.to_ascii_lowercase())
    } else {
        atoms.intern(name)
    }
}

/// The structure edits since the last update, which the next takes in place: it styles what was added or moved,
/// and splices it into the kept layout tree (see [`sprig_layout::Layouter::splice`]).
#[derive(Debug, Default)]
pub(crate) struct Splices {
    /// The elements whose children were added, moved or removed.
    pub parents: Vec<NodeId>,
    /// The removed nodes, every one of their subtrees', with the ids they had.
    pub removed: Vec<NodeId>,
    /// The roots of what was added: styled and laid out whole.
    pub inserted: Vec<NodeId>,
    /// The roots of what was moved: styled again, its boxes kept.
    pub moved: Vec<NodeId>,
}

impl Splices {
    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
    }

    pub fn clear(&mut self) {
        self.parents.clear();
        self.removed.clear();
        self.inserted.clear();
        self.moved.clear();
    }

    pub(crate) fn parent(&mut self, p: NodeId) {
        if self.parents.last() != Some(&p) {
            self.parents.push(p);
        }
    }
}

/// Markup parsed once by [`Document::template`], to copy into the page with [`Document::insert_template`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Template(NodeId);

impl Template {
    /// The template's element: kept out of the page, and the same for each copy.
    pub fn node(self) -> NodeId {
        self.0
    }
}

/// Why a structure edit was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The parent, the node, the template or the node to insert before is no longer in the tree (or never was
    /// from it).
    Stale,
    /// The parent is a text node, which holds no children.
    NotAParent,
    /// The node to insert before isn't a child of the parent.
    NotAChild,
    /// The node would be moved into itself, or under itself.
    IntoItself,
    /// The document node can't be moved, copied or removed.
    Root,
    /// A template's markup made no element, or more than one.
    NotOneElement,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EditError::Stale => "the node is no longer in the document",
            EditError::NotAParent => "a text node holds no children",
            EditError::NotAChild => "the node to insert before isn't a child of the parent",
            EditError::IntoItself => "a node can't be moved under itself",
            EditError::Root => "the document node can't be moved, copied or removed",
            EditError::NotOneElement => "a template's markup makes exactly one element",
        })
    }
}

impl std::error::Error for EditError {}

impl Document {
    /// Parses `html` and puts what it makes into `parent`, before its child `before` (`None`: after its last
    /// child). Returns the top-level nodes it made, in order. The next update takes them in.
    ///
    /// Markup errors in `html` are reported with the page's diagnostics, under the name "inserted html". A
    /// `<style>` or a `<link>` in it is reported and not applied: add style sheets with
    /// [`Document::set_stylesheet`]. The source is retained for inspection and later diagnostics, including
    /// those in inline styles. Templates and clones keep their original markup location.
    pub fn insert_html(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        html: &str,
    ) -> Result<Vec<NodeId>, EditError> {
        self.check_place(parent, before)?;
        let context = sprig_dom::Namespace::children_of(self.tree.element(parent), &self.atoms);
        let made = self.parse_fragment(html, "inserted html", context);
        for &copy in &made {
            match before {
                Some(b) => self.tree.insert_before(b, copy),
                None => self.tree.append(parent, copy),
            }
        }
        for &n in &made {
            self.find_fields(n, false);
            self.added(parent, n, false);
        }
        Ok(made)
    }

    /// Makes an element `tag` with the attributes `attrs`, puts it into `parent`, before its child `before`
    /// (`None`: after its last child), and returns it. The next update takes it in.
    ///
    /// This is how a front end builds the page without markup: nothing is parsed, and what's made is what
    /// [`Document::insert_html`] makes of the same element. Names are lowercase, as markup's are; one written
    /// otherwise is lowercased. An `input` made here is a text field as one in markup is.
    pub fn create_element(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        tag: &str,
        attrs: &[(&str, &str)],
    ) -> Result<NodeId, EditError> {
        self.check_place(parent, before)?;
        let context = sprig_dom::Namespace::children_of(self.tree.element(parent), &self.atoms);
        let node = self.build_element(tag, attrs);
        let e = self.tree.element_mut(node).expect("new element");
        e.namespace = context.element(self.atoms.name(e.tag));
        self.place(parent, before, node);
        self.find_fields(node, false);
        self.added(parent, node, false);
        Ok(node)
    }

    /// Makes a text node of `text`, puts it into `parent`, before its child `before` (`None`: after its last
    /// child), and returns it. [`Document::set_text`] changes its text. The next update takes it in.
    pub fn create_text(&mut self, parent: NodeId, before: Option<NodeId>, text: &str) -> Result<NodeId, EditError> {
        self.check_place(parent, before)?;
        let node = self.tree.create(NodeKind::Text(text.into()), Span::default());
        self.place(parent, before, node);
        self.added(parent, node, false);
        Ok(node)
    }

    /// An element in no parent yet, its names interned lowercase.
    pub(crate) fn build_element(&mut self, tag: &str, attrs: &[(&str, &str)]) -> NodeId {
        let mut e = Element::new(intern_lowercase(&mut self.atoms, tag));
        for &(name, value) in attrs {
            // Kept read as markup keeps them, for selectors and lookups.
            if name.eq_ignore_ascii_case("id") {
                e.id = Some(self.atoms.intern(value.trim()));
            } else if name.eq_ignore_ascii_case("class") {
                e.classes = value.split_ascii_whitespace().map(|c| self.atoms.intern(c)).collect();
            }
            e.attrs.push(Attr {
                name: intern_lowercase(&mut self.atoms, name),
                value: value.into(),
                value_span: Span::default(),
            });
        }
        self.tree.create(NodeKind::Element(e), Span::default())
    }

    fn place(&mut self, parent: NodeId, before: Option<NodeId>, node: NodeId) {
        match before {
            Some(b) => self.tree.insert_before(b, node),
            None => self.tree.append(parent, node),
        }
    }

    /// Parses `html`, one element and what's in it, into a template: kept out of the page, to put copies of
    /// into it with [`Document::insert_template`], each as cheap as [`Document::insert_clone`] and with no
    /// parsing. A template belongs to the document that made it; [`Document::drop_template`] frees it.
    ///
    /// Markup errors in `html` are reported as [`Document::insert_html`]'s are, under the name "template".
    /// Refused with [`EditError::NotOneElement`] unless `html` makes exactly one element (whitespace around it
    /// is dropped).
    pub fn template(&mut self, html: &str) -> Result<Template, EditError> {
        let made = self.parse_fragment(html, "template", sprig_dom::Namespace::Html);
        let mut element = None;
        let mut others = false;
        for &n in &made {
            match self.tree.get(n).map(|n| &n.kind) {
                Some(NodeKind::Element(_)) if element.is_none() => element = Some(n),
                Some(NodeKind::Text(t)) if t.trim().is_empty() => {}
                _ => others = true,
            }
        }
        let keep = element.filter(|_| !others);
        for &n in &made {
            if Some(n) != keep {
                self.tree.remove(n);
            }
        }
        keep.map(Template).ok_or(EditError::NotOneElement)
    }

    /// Puts a copy of `template` into `parent`, before its child `before` (`None`: after its last child), and
    /// returns it. The next update takes it in.
    pub fn insert_template(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        template: &Template,
    ) -> Result<NodeId, EditError> {
        self.insert_clone(parent, before, template.0)
    }

    /// Takes `node` and its subtree out of the page as a template, as [`Document::remove`] would, and returns it
    /// to copy back in with [`Document::insert_template`]: the template has its markup as it is now, without
    /// any user's interaction state. (What data binding does with a list's item.)
    pub fn take_template(&mut self, node: NodeId) -> Result<Template, EditError> {
        if self.tree.get(node).is_none() {
            return Err(EditError::Stale);
        }
        if node == self.tree.root() {
            return Err(EditError::Root);
        }
        let template = self.tree.clone_subtree(node);
        self.remove(node)?;
        Ok(Template(template))
    }

    /// Frees `template`'s nodes. Copies of it already in the page stay.
    pub fn drop_template(&mut self, template: Template) {
        if self.tree.get(template.0).is_some() && self.tree.node(template.0).parent().is_none() {
            self.tree.remove(template.0);
        }
    }

    /// Parses `html` into nodes of the tree that are in no parent yet, and returns its top-level ones in order.
    /// What's wrong in it is reported under `name`.
    fn parse_fragment(&mut self, html: &str, name: &str, context: sprig_dom::Namespace) -> Vec<NodeId> {
        // Parse with the document's source ID before grafting, so nodes and deferred diagnostics refer to
        // the fragment rather than to unrelated bytes in the original page.
        let source = self.sources.add(name, html);
        let markup = sprig_dom::markup::parse_in(source, html, &mut self.atoms, context);
        let type_name = self.atoms.intern("type");
        let input = self.atoms.get("input");
        let mut found: Vec<Diagnostic> = markup.diagnostics;
        let tree = &markup.tree;
        if let Some(input) = input {
            for n in tree.descendants(tree.root()) {
                if tree.element(n).is_some_and(|e| e.tag == input)
                    && let Some(d) = crate::field::planned_type(tree, n, type_name, source)
                {
                    found.push(d);
                }
            }
        }
        crate::field::hint_problems(tree, &self.atoms, tree.root(), source, &mut found);
        for block in &markup.style_blocks {
            let at = block.offset as usize;
            found.push(
                Diagnostic::warning(
                    "inserted-style",
                    source,
                    Span::new(at, at + block.text.len()),
                    "a `<style>` in inserted markup isn't applied",
                )
                .with_help("add the sheet with `Document::set_stylesheet`"),
            );
        }
        for link in &markup.style_links {
            found.push(
                Diagnostic::warning(
                    "inserted-style",
                    source,
                    link.span,
                    format!("the style sheet `{}` linked in inserted markup isn't loaded", link.href),
                )
                .with_help("add the sheet with `Document::set_stylesheet`"),
            );
        }
        self.parse_diagnostics.extend(found);
        tree.children(tree.root()).map(|n| self.tree.graft(tree, n)).collect()
    }

    /// Puts a copy of `template` and its subtree into `parent`, before its child `before` (`None`: after its last
    /// child), and returns it. The copy has the template's markup without any user's interaction state. The next
    /// update takes it in.
    pub fn insert_clone(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        template: NodeId,
    ) -> Result<NodeId, EditError> {
        self.check_place(parent, before)?;
        if self.tree.get(template).is_none() {
            return Err(EditError::Stale);
        }
        if template == self.tree.root() {
            return Err(EditError::Root);
        }
        let copy = self.tree.clone_subtree(template);
        match before {
            Some(b) => self.tree.insert_before(b, copy),
            None => self.tree.append(parent, copy),
        }
        self.find_fields(copy, false);
        self.added(parent, copy, false);
        Ok(copy)
    }

    /// Moves `node` and its subtree into `parent`, before its child `before` (`None`: after its last child). It
    /// keeps its interaction state, and the users' pointers, presses and focus stay on what they were on. The next
    /// update takes it in.
    pub fn move_node(&mut self, node: NodeId, parent: NodeId, before: Option<NodeId>) -> Result<(), EditError> {
        self.check_place(parent, before)?;
        if self.tree.get(node).is_none() {
            return Err(EditError::Stale);
        }
        if node == self.tree.root() {
            return Err(EditError::Root);
        }
        if self.tree.is_inside(parent, node) {
            return Err(EditError::IntoItself);
        }
        if before == Some(node) {
            return Ok(());
        }
        let stylesheet_moved = self
            .sheet_info
            .iter()
            .any(|s| s.owner.is_some_and(|owner| self.tree.is_inside(owner, node)));
        // The states it holds for users are taken off the old ancestors and put on the new ones.
        self.chain_above(node, false);
        if let Some(old) = self.tree.node(node).parent() {
            self.splices.parent(old);
            self.svgs_changed
                .extend(crate::svg::svg_root(&self.tree, &self.atoms, old));
        }
        match before {
            Some(b) => self.tree.insert_before(b, node),
            None => self.tree.append(parent, node),
        }
        self.chain_above(node, true);
        self.added(parent, node, true);
        if stylesheet_moved {
            self.reorder_stylesheets();
        }
        Ok(())
    }

    /// Removes `node` and its subtree from the page; their ids go stale. Users' pointers, presses and focus on
    /// any of them are let go of, as are the text fields, scroll offsets, translates and transitions they had.
    /// The next update takes it in.
    pub fn remove(&mut self, node: NodeId) -> Result<(), EditError> {
        if self.tree.get(node).is_none() {
            return Err(EditError::Stale);
        }
        if node == self.tree.root() {
            return Err(EditError::Root);
        }
        self.select_content_changed(node);
        self.area_content_changed(node);
        self.release_inside(node);
        // What's removed is let go of by the next update; its styles now, as its ids' slots may take new nodes.
        if let Some(parent) = self.tree.node(node).parent() {
            self.splices.parent(parent);
            self.svgs_changed
                .extend(crate::svg::svg_root(&self.tree, &self.atoms, parent));
        }
        let (svg, lottie) = (self.atoms.svg(), self.atoms.get("lottie"));
        let (mut svgs, mut lotties) = (false, false);
        let mut styles = self.current.as_mut().map(|c| &mut c.0.styles);
        let generated = self.tree.has_generated();
        for n in self.tree.descendants(node) {
            self.splices.removed.push(n);
            if let Some(styles) = styles.as_deref_mut() {
                styles.forget(n);
            }
            // Its generated boxes go with it.
            if generated {
                for g in self.tree.generated(n).into_iter().flatten() {
                    for d in self.tree.descendants(g) {
                        self.splices.removed.push(d);
                        if let Some(styles) = styles.as_deref_mut() {
                            styles.forget(d);
                        }
                    }
                }
            }
            if let Some(e) = self.tree.element(n) {
                svgs |= Some(e.tag) == svg;
                lotties |= Some(e.tag) == lottie;
            }
        }
        self.tree.remove(node);
        self.prune_stylesheets();
        self.media_changed(svgs, lotties);
        let tree = &self.tree;
        let live = |n: &NodeId| tree.get(*n).is_some();
        self.media.scroll.retain(|n, _| live(n));
        self.media.translate.retain(|n, _| live(n));
        self.media.effect_inputs.retain(|n, _| live(n));
        self.animating.retain(
            &self.media,
            &self.tree,
            #[cfg(feature = "event-trace")]
            (&self.atoms, self.events.frame),
        );
        self.media.tracks.retain(|t| live(&t.node));
        self.media.properties.retain(|t| live(&t.node));
        self.restyle.retain(|r| live(&r.node));
        self.restyle_at.clear();
        let at = self.restyle.iter().enumerate().map(|(i, r)| (r.node, i as u32));
        self.restyle_at.extend(at);
        self.texts_changed.retain(live);
        self.svgs_changed.retain(live);
        self.scrolled.retain(live);
        self.translated.retain(live);
        self.forget_fields();
        self.forget_events();
        self.forget_drags();
        Ok(())
    }

    /// Records that `node` was added to `parent`, or `moved` there, for the next update to take in.
    pub(crate) fn added(&mut self, parent: NodeId, node: NodeId, moved: bool) {
        self.splices.parent(parent);
        self.svgs_changed
            .extend(crate::svg::svg_root(&self.tree, &self.atoms, parent));
        if moved {
            self.splices.moved.push(node);
            // Under an element that isn't rendered it's unstyled, as it would be from the start.
            if parent != self.tree.root()
                && let Some((frame, _)) = &mut self.current
                && frame.styles.get(parent).is_none()
            {
                for n in self.tree.descendants(node) {
                    frame.styles.forget(n);
                }
            }
        } else {
            self.splices.inserted.push(node);
        }
        self.select_content_changed(node);
        self.area_content_changed(node);
        let (svg, lottie) = (self.atoms.svg(), self.atoms.get("lottie"));
        let (mut svgs, mut lotties) = (false, false);
        if svg.is_some() || lottie.is_some() {
            for n in self.tree.descendants(node) {
                if let Some(e) = self.tree.element(n) {
                    svgs |= Some(e.tag) == svg;
                    lotties |= Some(e.tag) == lottie;
                }
            }
        }
        self.media_changed(svgs, lotties);
    }

    /// After a structure edit: what's measured of scrolled containers' content is measured again, and the svg and
    /// `lottie` elements are found again when the edit had any.
    fn media_changed(&mut self, svgs: bool, lotties: bool) {
        self.scroll_ranges.clear();
        self.extents.clear();
        self.extents_stale = true;
        if svgs {
            self.has_svg = has_svg(&self.tree, &self.atoms);
        }
        if lotties {
            self.lotties = find_lotties(&self.tree, &self.atoms);
            self.find_playing();
        }
    }

    /// Whether `parent` can take a child before `before`.
    fn check_place(&self, parent: NodeId, before: Option<NodeId>) -> Result<(), EditError> {
        let p = self.tree.get(parent).ok_or(EditError::Stale)?;
        if matches!(p.kind, NodeKind::Text(_)) {
            return Err(EditError::NotAParent);
        }
        if let Some(b) = before {
            let b = self.tree.get(b).ok_or(EditError::Stale)?;
            if b.parent() != Some(parent) {
                return Err(EditError::NotAChild);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Damage, ElementState, User, Viewport};

    fn viewport() -> Viewport {
        Viewport {
            width: 400.0,
            height: 300.0,
            auto_height: true,
        }
    }

    const STYLE: &str = "<style>body { margin: 0; font-size: 14px } .list { padding: 4px; border: 1px solid #ccc } \
        .list:hover { background: #eef } li { padding: 2px; border-bottom: 1px solid #ddd } li:hover { color: red } \
        li:first-child { font-weight: bold } li + li { margin-top: 1px }</style>";

    fn page(lists: &[&[&str]]) -> String {
        let mut html = format!("<html><head>{STYLE}</head><body>");
        for (i, list) in lists.iter().enumerate() {
            html.push_str(&format!(r#"<ul class="list" id="l{i}">"#));
            for row in *list {
                html.push_str(&format!(r#"<li id="{row}">{row}</li>"#));
            }
            html.push_str("</ul>");
        }
        html.push_str("</body></html>");
        html
    }

    /// Updates `doc` and checks its frame against a fresh document read from `lists`' markup.
    fn matches(doc: &mut Document, lists: &[&[&str]]) -> Damage {
        let damage = doc.update(viewport());
        let live = doc.current().unwrap().display_list.clone();
        let fresh = Document::from_html("fresh.html", &page(lists))
            .frame(viewport())
            .display_list;
        assert_eq!(live, fresh, "{lists:?}");
        damage
    }

    fn id(doc: &Document, id: &str) -> NodeId {
        doc.element_by_id(id).unwrap()
    }

    #[test]
    fn built_nodes_draw_as_the_markup_they_stand_for() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a", "b"], &[]]));
        matches(&mut doc, &[&["a", "b"], &[]]);
        let (l0, l1) = (id(&doc, "l0"), id(&doc, "l1"));
        // An element with its text, at the end; one before a child; a name written in capitals.
        let c = doc.create_element(l0, None, "li", &[("id", "c")]).unwrap();
        let text = doc.create_text(c, None, "c").unwrap();
        // The list's new item is drawn into it with the list, not the page built again.
        assert!(matches!(matches(&mut doc, &[&["a", "b", "c"], &[]]), Damage::Splice(_)));
        assert_eq!(id(&doc, "c"), c);
        let b = id(&doc, "b");
        let x = doc.create_element(l0, Some(b), "LI", &[("ID", "x")]).unwrap();
        doc.create_text(x, None, "x").unwrap();
        let y = doc.create_element(l1, None, "li", &[("id", "y")]).unwrap();
        doc.create_text(y, None, "y").unwrap();
        matches(&mut doc, &[&["a", "x", "b", "c"], &["y"]]);
        // The text node takes new text as markup's would.
        doc.set_text(text, "x");
        doc.update(viewport());
        doc.set_text(text, "c");
        matches(&mut doc, &[&["a", "x", "b", "c"], &["y"]]);
        // Refused as markup's edits are.
        assert_eq!(doc.create_element(text, None, "b", &[]), Err(EditError::NotAParent));
        assert_eq!(doc.create_text(l1, Some(b), "z"), Err(EditError::NotAChild));
        // An input made here is a field.
        let field = doc.create_element(l1, None, "input", &[("value", "hi")]).unwrap();
        doc.update(viewport());
        assert_eq!(doc.value(field), Some("hi"));
    }

    #[test]
    fn edits_draw_as_the_markup_they_make() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a", "b"], &[]]));
        matches(&mut doc, &[&["a", "b"], &[]]);
        let (l0, l1) = (id(&doc, "l0"), id(&doc, "l1"));
        // At the end, then before a child, several at once.
        let made = doc.insert_html(l0, None, r#"<li id="c">c</li>"#).unwrap();
        assert_eq!(made, vec![id(&doc, "c")]);
        // The list's new item is drawn into it with the list, not the page built again.
        assert!(matches!(matches(&mut doc, &[&["a", "b", "c"], &[]]), Damage::Splice(_)));
        let b = id(&doc, "b");
        let made = doc
            .insert_html(l0, Some(b), r#"<li id="x">x</li><li id="y">y</li>"#)
            .unwrap();
        assert_eq!(made.len(), 2);
        matches(&mut doc, &[&["a", "x", "y", "b", "c"], &[]]);
        // A copy, a move to the other list and back to the front, then removals.
        let c = id(&doc, "c");
        let copy = doc.insert_clone(l1, None, c).unwrap();
        matches(&mut doc, &[&["a", "x", "y", "b", "c"], &["c"]]);
        assert!(doc.remove(copy).is_ok());
        doc.move_node(b, l1, None).unwrap();
        matches(&mut doc, &[&["a", "x", "y", "c"], &["b"]]);
        let a = id(&doc, "a");
        doc.move_node(c, l0, Some(a)).unwrap();
        matches(&mut doc, &[&["c", "a", "x", "y"], &["b"]]);
        doc.remove(id(&doc, "x")).unwrap();
        doc.remove(id(&doc, "y")).unwrap();
        matches(&mut doc, &[&["c", "a"], &["b"]]);
        // Updates in place still work after.
        let text = doc.tree().children(a).next().unwrap();
        doc.set_text(text, "z");
        doc.set_attr(a, "id", Some("z"));
        let damage = matches(&mut doc, &[&["c", "z"], &["b"]]);
        assert!(matches!(damage, Damage::Paint(_)), "{damage:?}");
    }

    #[test]
    fn templates_copy_in_without_parsing() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a"], &[]]));
        matches(&mut doc, &[&["a"], &[]]);
        let t = doc
            .template(
                "
  <li id=\"t\">t</li>
",
            )
            .unwrap();
        // Kept out of the page: not drawn, not found.
        assert_eq!(doc.element_by_id("t"), None);
        assert!(matches!(matches(&mut doc, &[&["a"], &[]]), Damage::None));
        let (l0, l1) = (id(&doc, "l0"), id(&doc, "l1"));
        let first = doc.insert_template(l0, None, &t).unwrap();
        doc.insert_template(l1, None, &t).unwrap();
        doc.insert_template(l0, Some(id(&doc, "a")), &t).unwrap();
        assert_ne!(first, t.node());
        matches(&mut doc, &[&["t", "a", "t"], &["t"]]);
        // Copies stay when it's dropped, and edits to a copy are that copy's.
        doc.drop_template(t);
        assert!(doc.tree().get(t.node()).is_none());
        assert_eq!(doc.insert_template(l1, None, &t), Err(EditError::Stale));
        let text = doc.tree().children(first).next().unwrap();
        doc.set_text(text, "u");
        doc.set_attr(first, "id", Some("u"));
        matches(&mut doc, &[&["t", "a", "u"], &["t"]]);
        // One element, or it's refused.
        assert_eq!(doc.template("<li>a</li><li>b</li>"), Err(EditError::NotOneElement));
        assert_eq!(doc.template("text"), Err(EditError::NotOneElement));
        assert_eq!(doc.template(""), Err(EditError::NotOneElement));
        let live = doc.tree().len();
        doc.template("<p>x</p> y").unwrap_err();
        assert_eq!(doc.tree().len(), live, "a refused template leaves nothing behind");
    }

    #[test]
    fn edits_are_spliced_into_the_layout() {
        // Without a selector that tests a child's place among its siblings, and with one.
        let plain = "<style>body { margin: 0 } li { padding: 2px; border-bottom: 1px solid #ddd }             .list > li { color: blue }</style>";
        for style in [plain, STYLE] {
            let page = |lists: &[&[&str]]| page(lists).replacen(STYLE, style, 1);
            let check = |doc: &mut Document, lists: &[&[&str]]| {
                let builds = doc.layouter.builds();
                doc.update(viewport());
                let live = doc.current().unwrap().display_list.clone();
                let fresh = Document::from_html("fresh.html", &page(lists))
                    .frame(viewport())
                    .display_list;
                assert_eq!(live, fresh, "{style} {lists:?}");
                assert_eq!(doc.layouter.builds(), builds, "built again: {style} {lists:?}");
            };
            let mut doc = Document::from_html("edit.html", &page(&[&["a", "b", "c"], &[]]));
            doc.update(viewport());
            let (l0, l1) = (id(&doc, "l0"), id(&doc, "l1"));
            // A feed: the newest at the top, the oldest let go of, the new row's text set before the update.
            let a = id(&doc, "a");
            doc.remove(id(&doc, "c")).unwrap();
            let row = doc.insert_clone(l0, Some(a), a).unwrap();
            doc.set_attr(row, "id", Some("n"));
            let text = doc.tree().children(row).next().unwrap();
            doc.set_text(text, "n");
            check(&mut doc, &[&["n", "a", "b"], &[]]);
            // Several at once, a move to the other list, and a removal in the same update.
            doc.insert_html(l0, None, r#"<li id="x">x</li><li id="y">y</li>"#)
                .unwrap();
            doc.move_node(a, l1, None).unwrap();
            doc.remove(id(&doc, "b")).unwrap();
            check(&mut doc, &[&["n", "x", "y"], &["a"]]);
            // Into what was just added, and out of the lists altogether.
            let y = id(&doc, "y");
            doc.remove(y).unwrap();
            let made = doc.insert_html(l1, Some(a), r#"<li id="z">z</li>"#).unwrap();
            doc.move_node(made[0], l0, None).unwrap();
            check(&mut doc, &[&["n", "x", "z"], &["a"]]);
        }
    }

    #[test]
    fn a_feed_keeps_its_layout_tree() {
        let feed = |first: usize| {
            let mut html = String::from(
                "<style>body { margin: 0 } .list { height: 120px; overflow-y: scroll }                  .row { display: flex; justify-content: space-between; padding: 2px 6px }                  .v { color: #888 }</style><body><div class=\"list\" id=\"list\">",
            );
            for k in (first..first + 8).rev() {
                html.push_str(&format!(
                    r#"<div class="row"><span>Row {k}</span><span class="v">{}</span></div>"#,
                    k * 7
                ));
            }
            html.push_str("</div></body>");
            html
        };
        let mut doc = Document::from_html("feed.html", &feed(0));
        doc.update(viewport());
        let builds = doc.layouter.builds();
        let list = id(&doc, "list");
        for i in 1..40 {
            let tree = doc.tree();
            let (first, last) = (
                tree.node(list).first_child().unwrap(),
                tree.node(list).last_child().unwrap(),
            );
            doc.remove(last).unwrap();
            let row = doc.insert_clone(list, Some(first), first).unwrap();
            let spans: Vec<NodeId> = doc.tree().children(row).collect();
            let k = i + 7;
            for (span, text) in spans.into_iter().zip([format!("Row {k}"), format!("{}", k * 7)]) {
                let t = doc.tree().node(span).first_child().unwrap();
                doc.set_text(t, &text);
            }
            doc.update(viewport());
            let fresh = Document::from_html("fresh.html", &feed(i))
                .frame(viewport())
                .display_list;
            assert_eq!(doc.current().unwrap().display_list, fresh, "frame {i}");
        }
        // Built again only to let go of the boxes the removed rows left behind.
        let rebuilt = doc.layouter.builds() - builds;
        assert!((1..=8).contains(&rebuilt), "{rebuilt}");
    }

    #[test]
    fn inline_edits_build_the_layout_again() {
        let mut doc = Document::from_html("edit.html", r#"<body><p id="p">one <b id="b">two</b></p></body>"#);
        doc.update(viewport());
        let builds = doc.layouter.builds();
        let p = id(&doc, "p");
        doc.insert_html(p, None, " <b>three</b>").unwrap();
        doc.remove(id(&doc, "b")).unwrap();
        doc.update(viewport());
        assert_eq!(doc.layouter.builds(), builds + 1);
        let fresh = Document::from_html("fresh.html", r#"<body><p id="p">one  <b>three</b></p></body>"#)
            .frame(viewport())
            .display_list;
        assert_eq!(doc.current().unwrap().display_list, fresh);
    }

    #[test]
    fn bad_edits_are_refused() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a", "b"], &["c"]]));
        doc.update(viewport());
        let (l0, l1, a, c) = (id(&doc, "l0"), id(&doc, "l1"), id(&doc, "a"), id(&doc, "c"));
        let text = doc.tree().children(a).next().unwrap();
        let root = doc.tree().root();
        assert_eq!(doc.insert_html(l0, Some(c), "<li>x</li>"), Err(EditError::NotAChild));
        assert_eq!(doc.insert_html(text, None, "<b>x</b>"), Err(EditError::NotAParent));
        assert_eq!(doc.move_node(l0, a, None), Err(EditError::IntoItself));
        assert_eq!(doc.move_node(l0, l0, None), Err(EditError::IntoItself));
        assert_eq!(doc.remove(root), Err(EditError::Root));
        assert_eq!(doc.insert_clone(l1, None, root), Err(EditError::Root));
        doc.remove(l1).unwrap();
        assert_eq!(doc.remove(l1), Err(EditError::Stale));
        assert_eq!(doc.remove(c), Err(EditError::Stale));
        assert_eq!(doc.insert_html(l1, None, "<li>x</li>"), Err(EditError::Stale));
        assert_eq!(doc.insert_clone(l0, None, c), Err(EditError::Stale));
        // Refused edits change nothing; the removal draws as markup without the list.
        matches(&mut doc, &[&["a", "b"]]);
        // Stale ids are refused by the other setters too.
        assert!(!doc.set_class(c, "x", true));
        assert!(!doc.set_text(c, "x"));
    }

    #[test]
    fn removing_what_users_are_on_lets_go_of_it() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a", "b"], &["c"]]));
        doc.update(viewport());
        let (l0, l1, a, b, c) = (
            id(&doc, "l0"),
            id(&doc, "l1"),
            id(&doc, "a"),
            id(&doc, "b"),
            id(&doc, "c"),
        );
        let second = User::new(2).unwrap();
        doc.set_hovered(User::FIRST, Some(a));
        doc.set_pressed(second, Some(b));
        let state = |doc: &Document, n: NodeId| doc.tree().node(n).state;
        assert!(state(&doc, l0).contains(ElementState::HOVER));
        assert!(state(&doc, l0).contains(ElementState::ACTIVE));
        doc.remove(a).unwrap();
        assert_eq!(doc.hovered(User::FIRST), None);
        assert!(!state(&doc, l0).contains(ElementState::HOVER));
        assert!(state(&doc, l0).contains(ElementState::ACTIVE));
        // Moving keeps the press on what it's on, and moves it to the new ancestors.
        doc.move_node(b, l1, Some(c)).unwrap();
        assert!(!state(&doc, l0).contains(ElementState::ACTIVE));
        assert!(state(&doc, l1).contains(ElementState::ACTIVE));
        assert!(state(&doc, b).contains(ElementState::ACTIVE));
        doc.remove(l1).unwrap();
        doc.update(viewport());
        let body = doc.tree().node(l0).parent().unwrap();
        assert!(!state(&doc, body).contains(ElementState::ACTIVE));
    }

    #[test]
    fn inserted_fields_and_styles() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a"]]));
        doc.update(viewport());
        let l0 = id(&doc, "l0");
        let made = doc
            .insert_html(
                l0,
                None,
                r#"<li><input id="f" value="hi"></li><style>li { color: red }</style><li><input type="date"></li>"#,
            )
            .unwrap();
        assert_eq!(made.len(), 3);
        let f = id(&doc, "f");
        assert_eq!(doc.value(f), Some("hi"));
        let codes: Vec<_> = doc.diagnostics().iter().map(|d| d.code).collect();
        assert!(codes.contains(&"inserted-style"), "{codes:?}");
        assert!(codes.contains(&"planned-input-type"), "{codes:?}");
        doc.update(viewport());
        // Focused and edited, then removed: its field is let go of.
        assert!(doc.focus(User::FIRST, Some(f), crate::FocusFrom::Pointer));
        doc.update(viewport());
        doc.remove(made[0]).unwrap();
        assert_eq!(doc.focused(User::FIRST), None);
        assert_eq!(doc.value(f), None);
        doc.update(viewport());
    }

    #[test]
    fn removed_scrollers_forget_their_offsets() {
        let mut doc = Document::from_html(
            "edit.html",
            r#"<body><div id="s" style="height: 20px; overflow-y: scroll"><p>a</p><p>b</p><p>c</p></div></body>"#,
        );
        doc.update(viewport());
        let s = id(&doc, "s");
        assert!(doc.scroll_to(s, (0.0, 10.0)));
        doc.update(viewport());
        doc.remove(s).unwrap();
        assert!(doc.media.scroll.is_empty());
        assert_eq!(doc.update(viewport()), Damage::Full);
    }
}

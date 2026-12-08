//! Adding, moving and removing elements: the page's structure, changed after it's read.

use sprig_dom::{Diagnostic, NodeId, NodeKind, Span};

use crate::Document;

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
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            EditError::Stale => "the node is no longer in the document",
            EditError::NotAParent => "a text node holds no children",
            EditError::NotAChild => "the node to insert before isn't a child of the parent",
            EditError::IntoItself => "a node can't be moved under itself",
            EditError::Root => "the document node can't be moved, copied or removed",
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
    /// [`Document::set_stylesheet`]. Diagnostics found later in what it made (an inline style's, say) point at
    /// no place in it.
    pub fn insert_html(
        &mut self,
        parent: NodeId,
        before: Option<NodeId>,
        html: &str,
    ) -> Result<Vec<NodeId>, EditError> {
        self.check_place(parent, before)?;
        // Parsed into a tree of its own, then copied in: its spans are in its own text, which is kept only when
        // there's something to report in it.
        let markup = sprig_dom::markup::parse(self.page, html, &mut self.atoms);
        let type_name = self.atoms.intern("type");
        let input = self.atoms.get("input");
        let mut found: Vec<Diagnostic> = markup.diagnostics;
        let tree = &markup.tree;
        if let Some(input) = input {
            for n in tree.descendants(tree.root()) {
                if tree.element(n).is_some_and(|e| e.tag == input)
                    && let Some(d) = crate::field::planned_type(tree, n, type_name, self.page)
                {
                    found.push(d);
                }
            }
        }
        for block in &markup.style_blocks {
            let at = block.offset as usize;
            found.push(
                Diagnostic::warning(
                    "inserted-style",
                    self.page,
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
                    self.page,
                    link.span,
                    format!("the style sheet `{}` linked in inserted markup isn't loaded", link.href),
                )
                .with_help("add the sheet with `Document::set_stylesheet`"),
            );
        }
        if !found.is_empty() {
            let source = self.sources.add("inserted html", html);
            for mut d in found {
                d.source = source;
                self.parse_diagnostics.push(d);
            }
        }
        let made: Vec<NodeId> = tree
            .children(tree.root())
            .map(|n| {
                let copy = self.tree.graft(tree, n);
                match before {
                    Some(b) => self.tree.insert_before(b, copy),
                    None => self.tree.append(parent, copy),
                }
                copy
            })
            .collect();
        for &n in &made {
            self.find_fields(n, false);
        }
        self.restructured();
        Ok(made)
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
        self.restructured();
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
        // The states it holds for users are taken off the old ancestors and put on the new ones.
        self.chain_above(node, false);
        match before {
            Some(b) => self.tree.insert_before(b, node),
            None => self.tree.append(parent, node),
        }
        self.chain_above(node, true);
        self.restructured();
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
        self.release_inside(node);
        self.tree.remove(node);
        let tree = &self.tree;
        let live = |n: &NodeId| tree.get(*n).is_some();
        self.media.scroll.retain(|n, _| live(n));
        self.media.translate.retain(|n, _| live(n));
        self.media.tracks.retain(|t| live(&t.node));
        self.restyle.retain(|r| live(&r.node));
        self.texts_changed.retain(live);
        self.svgs_changed.retain(live);
        self.scrolled.retain(live);
        self.translated.retain(live);
        self.forget_fields();
        self.restructured();
        Ok(())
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
    fn edits_draw_as_the_markup_they_make() {
        let mut doc = Document::from_html("edit.html", &page(&[&["a", "b"], &[]]));
        matches(&mut doc, &[&["a", "b"], &[]]);
        let (l0, l1) = (id(&doc, "l0"), id(&doc, "l1"));
        // At the end, then before a child, several at once.
        let made = doc.insert_html(l0, None, r#"<li id="c">c</li>"#).unwrap();
        assert_eq!(made, vec![id(&doc, "c")]);
        assert_eq!(matches(&mut doc, &[&["a", "b", "c"], &[]]), Damage::Full);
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
                r#"<li><input id="f" value="hi"></li><style>li { color: red }</style><li><input type="range"></li>"#,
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

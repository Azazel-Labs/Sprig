//! Changing the tree from code: elements, classes, states, attributes and text.

use super::*;

impl Document {
    /// Appends a copy of `template` and its subtree to `parent`. The next update takes it in.
    pub(crate) fn append_clone(&mut self, parent: NodeId, template: NodeId) -> NodeId {
        let copy = self.tree.clone_subtree(template);
        self.tree.append(parent, copy);
        self.added(parent, copy, false);
        copy
    }

    /// Appends a new, empty element to `parent`. The next update takes it in.
    pub(crate) fn append_element(&mut self, parent: NodeId, tag: &str) -> NodeId {
        let node = self.build_element(tag, &[]);
        self.tree.append(parent, node);
        self.added(parent, node, false);
        node
    }

    /// Records that nodes were added, moved or removed.
    pub(crate) fn restructured(&mut self) {
        self.restructured = true;
        self.scroll_ranges.clear();
        self.extents.clear();
        self.extents_stale = true;
        self.lotties = find_lotties(&self.tree, &self.atoms);
        self.has_svg = has_svg(&self.tree, &self.atoms);
        self.find_playing();
        self.imgs = find_tagged(&self.tree, &self.atoms, "img");
        self.find_shown();
    }
}

impl Document {
    /// The page's `<body>`, if it has one: a [`Document::new`] one does.
    pub fn body(&self) -> Option<NodeId> {
        let body = self.atoms.get("body")?;
        self.tree
            .descendants(self.tree.root())
            .find(|&n| self.tree.element(n).is_some_and(|e| e.tag == body))
    }

    /// The first element with `id`.
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        let id = self.atoms.get(id)?;
        self.tree
            .descendants(self.tree.root())
            .find(|&n| self.tree.element(n).is_some_and(|e| e.id == Some(id)))
    }

    /// Adds or removes one class token. Returns whether the element's classes changed.
    /// Empty names or names containing ASCII whitespace are rejected without changing the element.
    /// For repeated mutations, register a [`crate::ClassId`] with [`Document::class`] once.
    pub fn set_class(&mut self, node: NodeId, class: &str, on: bool) -> bool {
        let Ok(class) = self.class(class) else { return false };
        self.set_class_id(node, class, on).unwrap_or(false)
    }

    /// Turns an element's own interaction state on or off (`:hover`, `:active`, `:focus` and the rest), apart
    /// from any user's. Hosts mostly move users' states instead, which keep these in step with them and set
    /// them on ancestors too, as CSS does: see [`Document::set_hovered`], [`Document::set_pressed`] and
    /// [`Document::focus`].
    pub fn set_state(&mut self, node: NodeId, state: ElementState, on: bool) -> bool {
        let Some(n) = self.tree.get_mut(node) else { return false };
        if !matches!(n.kind, NodeKind::Element(_)) || n.state.contains(state) == on {
            return false;
        }
        n.state.set(state, on);
        self.restyle_from(node, &[Feature::State]);
        true
    }

    /// Records that the code at `site` built node `node`, for the inspector to show as where it was built:
    /// `doc.set_site(node, CodeSite::caller())` in a `#[track_caller]` function names its caller. Copies keep
    /// their original's site. It changes nothing drawn, and returns false when `node` isn't in the page.
    pub fn set_site(&mut self, node: NodeId, site: CodeSite) -> bool {
        if self.tree.get(node).is_none() {
            return false;
        }
        self.tree.set_site(node, site);
        true
    }

    /// Forgets where code built node `node`.
    pub fn clear_site(&mut self, node: NodeId) {
        self.tree.clear_site(node);
    }

    /// Where code built node `node` ([`Document::set_site`]), when code said.
    pub fn site(&self, node: NodeId) -> Option<&CodeSite> {
        self.tree.site(node)
    }

    /// Sets an attribute, or removes it with `None`. `class` and `id` set the element's classes and id too.
    /// Names are kept lowercase, as markup keeps them (SVG's `viewBox` is `viewbox`).
    pub fn set_attr(&mut self, node: NodeId, name: &str, value: Option<&str>) -> bool {
        let lower;
        let name = if name.bytes().any(|b| b.is_ascii_uppercase()) {
            lower = name.to_ascii_lowercase();
            lower.as_str()
        } else {
            name
        };
        let name_atom = self.atoms.intern(name);
        let Some(e) = self.tree.element(node) else { return false };
        if e.attr(name_atom).map(|a| a.value.as_str()) == value {
            return false;
        }
        let mut features = std::mem::take(&mut self.features);
        features.clear();
        features.push(Feature::Attr(name_atom));
        match name {
            "class" => {
                let new: sprig_dom::Classes = value
                    .unwrap_or("")
                    .split_ascii_whitespace()
                    .map(|c| self.atoms.intern(c))
                    .collect();
                let e = self.tree.element_mut(node).expect("an element");
                features.extend(e.classes.iter().chain(&new).map(|&c| Feature::Class(c)));
                e.classes = new;
            }
            "id" => {
                let new = value.map(|v| self.atoms.intern(v));
                let e = self.tree.element_mut(node).expect("an element");
                features.extend(e.id.into_iter().chain(new).map(Feature::Id));
                e.id = new;
            }
            // `:disabled` and `:enabled` read it.
            "disabled" => features.push(Feature::State),
            _ => {}
        }
        set_attr_value(self.tree.element_mut(node).expect("an element"), name_atom, value);
        if name == "media" {
            self.stylesheet_media_changed(node);
        }
        self.restyle_from(node, &features);
        self.features = features;
        // These say whether it can have the focus.
        if matches!(name, "disabled" | "tabindex" | "href") {
            self.check_focus(node);
        }
        if self
            .atoms
            .get("lottie")
            .is_some_and(|l| self.tree.element(node).is_some_and(|e| e.tag == l))
        {
            self.svgs_changed.push(node);
            if matches!(name, "width" | "height") {
                self.texts_changed.push(node);
            }
            if matches!(name, "src" | "loop") {
                self.find_playing();
            }
        }
        if matches!(name, "src" | "width" | "height")
            && self
                .atoms
                .get("img")
                .is_some_and(|l| self.tree.element(node).is_some_and(|e| e.tag == l))
        {
            if name == "src" {
                self.find_shown();
            } else {
                self.texts_changed.push(node);
            }
        }
        if let Some(svg) = svg_root(&self.tree, &self.atoms, node) {
            self.svgs_changed.push(svg);
            // An svg's size comes from these.
            if svg == node && matches!(name, "width" | "height" | "viewbox") {
                self.texts_changed.push(node);
            }
        }
        if matches!(
            name,
            "value" | "placeholder" | "type" | "checked" | "min" | "max" | "step"
        ) {
            self.field_attr_changed(node, name);
        }
        if field::is_hint_attr(name) {
            self.hint_attr_changed(node, name);
        }
        if matches!(name, "selected" | "label" | "value" | "disabled" | "multiple" | "size") {
            self.select_attr_changed(node, name);
        }
        true
    }

    /// Replaces a text node's text, or an element's first text child's, as the C API's `sprig_document_set_text`
    /// does. Returns whether it changed: false too for an element with no text in it.
    pub fn set_text(&mut self, node: NodeId, text: &str) -> bool {
        let is_text = |tree: &Tree, n: NodeId| tree.get(n).is_some_and(|x| matches!(x.kind, NodeKind::Text(_)));
        let node = if is_text(&self.tree, node) {
            node
        } else {
            match self.tree.children(node).find(|&c| is_text(&self.tree, c)) {
                Some(c) => c,
                None => return false,
            }
        };
        let Some(n) = self.tree.get_mut(node) else { return false };
        match &mut n.kind {
            NodeKind::Text(t) if t != text => t.set(text),
            _ => return false,
        }
        // Text in an svg is part of its drawing, which repaints; layout doesn't see it.
        let svg = if self.has_svg {
            svg_root(&self.tree, &self.atoms, node)
        } else {
            None
        };
        match svg {
            Some(svg) => self.svgs_changed.push(svg),
            None => self.texts_changed.push(node),
        }
        self.select_content_changed(node);
        self.area_content_changed(node);
        true
    }
}

/// Sets or removes an attribute's value, keeping its place.
pub(crate) fn set_attr_value(e: &mut sprig_dom::Element, name: Atom, value: Option<&str>) {
    let at = e.attrs.iter().position(|a| a.name == name);
    match (at, value) {
        (Some(i), Some(v)) => e.attrs[i].value.set(v),
        (Some(i), None) => {
            e.attrs.remove(i);
        }
        (None, Some(v)) => e.attrs.push(Attr {
            name,
            value: v.into(),
            value_span: Span::default(),
        }),
        (None, None) => {}
    }
}

pub(crate) fn num(v: f32) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

pub(crate) fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

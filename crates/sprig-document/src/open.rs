//! Opening a document: from markup, with its style sheets, images, animations, fonts and effects.

use super::*;

impl Document {
    /// An empty page: an `<html>` with an empty `<body>` ([`Document::body`]), for an app that builds all its UI
    /// from code, such as an immediate-mode one, with no markup to start from.
    pub fn new() -> Document {
        Document::from_html("untitled", "<html><body></body></html>")
    }

    /// Parses a page. `name` is what diagnostics call it.
    pub fn from_html(name: &str, html: &str) -> Document {
        let mut sources = Sources::default();
        let mut atoms = Atoms::default();
        let ua_source = sources.add("<user-agent>", USER_AGENT_CSS);
        let mut ua_diags = Vec::new();
        let (ua, ua_shared) = parse_sheet_shared(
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
            owner: None,
            diagnostics: Vec::new(),
            media_diagnostics: Vec::new(),
            shared: ua_shared,
        }];
        for (i, block) in markup.style_blocks.iter().enumerate() {
            let mut diagnostics = Vec::new();
            let (mut sheet, shared) = parse_sheet_shared(
                &block.text,
                page,
                block.offset,
                Origin::Author,
                &mut atoms,
                &mut diagnostics,
            );
            let (condition, media_diagnostics) = stylesheet::condition(&markup.tree, &atoms, block.node, page);
            sheet.condition = condition;
            sheets.push(sheet);
            sheet_info.push(SheetInfo {
                name: format!("{name}#style{i}"),
                owner: Some(block.node),
                diagnostics,
                media_diagnostics,
                shared,
            });
        }
        // Searched for only when the page has their tags.
        let read_lottie = atoms.get("lottie").is_some_and(|tag| markup.read_tag(tag));
        let read_svg = atoms.svg().is_some_and(|tag| markup.read_tag(tag));
        let read_img = atoms.get("img").is_some_and(|tag| markup.read_tag(tag));
        // The style sheet names these, so their atoms are always there: a page searches for them only with one.
        let read_fields = ["input", "select", "textarea"]
            .iter()
            .any(|name| atoms.get(name).is_some_and(|tag| markup.read_tag(tag)));
        let tree = markup.tree;
        let lotties = if read_lottie {
            find_lotties(&tree, &atoms)
        } else {
            Vec::new()
        };
        let has_svg = read_svg && has_svg(&tree, &atoms);
        let imgs = if read_img {
            find_tagged(&tree, &atoms, "img")
        } else {
            Vec::new()
        };
        let lottie_attrs = [atoms.intern("src"), atoms.intern("loop")];
        let mut doc = Document {
            #[cfg(feature = "inspect")]
            motion_captures: Default::default(),
            handle_scope: classes::new_scope(),
            media_preferences: MediaPreferences::default(),
            media_input: MediaInput::default(),
            media_resolution: MediaResolution::default(),
            sources,
            atoms,
            tree,
            page,
            parse_diagnostics: markup.diagnostics,
            sheets,
            sheet_info,
            index: None,
            engine: TextEngine::new(),
            fonts_sent: 0,
            pending_links: markup.style_links,
            linked: Vec::new(),
            current: None,
            restyle: Vec::new(),
            restyle_at: FastMap::default(),
            texts_changed: Vec::new(),
            svgs_changed: Vec::new(),
            scrolled: Vec::new(),
            translated: Vec::new(),
            repainted: Vec::new(),
            scroll_ranges: Vec::new(),
            extents: Vec::new(),
            extents_stale: true,
            work: UpdateWork::default(),
            generated_context: generated::ContextState::default(),
            features: Vec::new(),
            media: Media::default(),
            lotties,
            imgs,
            has_svg,
            restructured: false,
            splices: Default::default(),
            lottie_attrs,
            layouter: Layouter::default(),
            users: Default::default(),
            navigation_focus: 0,
            domain: None,
            fields: Default::default(),
            controls: Default::default(),
            selects: Default::default(),
            input: Default::default(),
            events: Default::default(),
            drags: Default::default(),
            density: Default::default(),
            animating: Default::default(),
            registered: Arc::from([]),
            selections: Default::default(),
            clipboard: None,
            timing: Default::default(),
            history: Default::default(),
        };
        if read_fields {
            doc.find_fields(doc.tree.root(), true);
        }
        doc.check_drop_actions(doc.tree.root());
        let mut found = Vec::new();
        field::hint_problems(&doc.tree, &doc.atoms, doc.tree.root(), doc.page, &mut found);
        doc.parse_diagnostics.extend(found);
        doc
    }

    /// Reads a page from disk, with the style sheets it links to (relative to the page).
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Document> {
        let path = path.as_ref();
        let html = std::fs::read_to_string(path)?;
        let mut doc = Document::from_html(&path.display().to_string(), &html);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        doc.load_links(&dir);
        doc.load_animations(&dir);
        doc.load_images(&dir);
        Ok(doc)
    }

    /// Loads the animations of `lottie` elements whose `src` isn't loaded yet, relative to `dir`, reporting the
    /// ones that can't be read.
    pub fn load_animations(&mut self, dir: &Path) {
        let mut linked = Vec::new();
        self.load_animations_with(|src| {
            let file = dir.join(src);
            let json = std::fs::read_to_string(&file).map_err(|e| e.to_string());
            linked.push(file);
            json
        });
        self.linked.extend(linked);
    }

    /// Loads the animations of `lottie` elements whose `src` isn't loaded yet, as [`Document::load_animations`]
    /// does, from `read`, which returns an animation's JSON from its `src` or why it can't: for a host that
    /// keeps its files somewhere other than a directory.
    pub fn load_animations_with(&mut self, mut read: impl FnMut(&str) -> Result<String, String>) {
        let mut srcs: Vec<(String, Span)> = Vec::new();
        for n in self.lotties() {
            if let Some(src) = self.attr(n, "src")
                && !self.media.animations.contains_key(src)
                && !srcs.iter().any(|(s, _)| s == src)
            {
                srcs.push((src.to_string(), self.tree.node(n).span));
            }
        }
        for (src, span) in srcs {
            match read(&src).and_then(|json| self.set_animation(&src, &json)) {
                Ok(warnings) => self.unsupported(&src, span, &warnings),
                Err(e) => self.parse_diagnostics.push(Diagnostic::error(
                    "missing-animation",
                    self.page,
                    span,
                    format!("can't load the animation `{src}`: {e}"),
                )),
            }
        }
    }

    /// Loads (or replaces) the Lottie animation that `lottie` elements with `src` play, from its JSON, as
    /// [`Document::set_animation`] does, and makes what the file uses that isn't drawn diagnostics: for a host
    /// handing over files it read itself.
    pub fn load_animation(&mut self, src: &str, json: &str) -> Result<(), String> {
        let warnings = self.set_animation(src, json)?;
        let span = self
            .lotties()
            .find(|&n| self.attr(n, "src") == Some(src))
            .map_or_else(Span::default, |n| self.tree.node(n).span);
        self.unsupported(src, span, &warnings);
        Ok(())
    }

    /// Diagnoses what the animation `src` uses that isn't drawn, at `span`.
    fn unsupported(&mut self, src: &str, span: Span, warnings: &[String]) {
        self.parse_diagnostics.extend(warnings.iter().map(|w| {
            Diagnostic::warning(
                "lottie-unsupported",
                self.page,
                span,
                format!("the animation `{src}` uses what Sprig doesn't draw: {w}"),
            )
        }));
    }

    /// Loads (or replaces) the Lottie animation that `lottie` elements with `src` play, from its JSON. Returns
    /// what the file uses that isn't drawn.
    pub fn set_animation(&mut self, src: &str, json: &str) -> Result<Vec<String>, String> {
        let mut anim = Animation::parse(json)?;
        if anim.uses_fonts() {
            anim.set_fonts(&mut self.engine);
        }
        let warnings = anim.warnings.clone();
        // The image files it names that are loaded already; the others are loaded as images are.
        let files: Vec<String> = anim.image_files().into_iter().map(str::to_string).collect();
        for file in files {
            if let Some(image) = self.media.sources.get(&animation_image(src, &file)) {
                anim.set_image(&file, Arc::clone(image));
            }
        }
        self.media.animations.insert(src.to_string(), Arc::new(anim));
        let nodes: Vec<NodeId> = self.lotties().filter(|&n| self.attr(n, "src") == Some(src)).collect();
        self.svgs_changed.extend(nodes);
        self.find_playing();
        Ok(warnings)
    }

    /// Loads the images that `img` elements' `src` and `background-image`'s and `border-image`'s `url()` name and
    /// that aren't loaded yet, relative to `dir`, reporting the ones that can't be read. An address with a
    /// `#xywh=` fragment names a region of the file before the `#` (see [`Media::sprite`]): the file is loaded
    /// once for all its regions.
    pub fn load_images(&mut self, dir: &Path) {
        let mut linked = Vec::new();
        self.load_images_with(|src| {
            let file = dir.join(src);
            let bytes = std::fs::read(&file).map_err(|e| e.to_string());
            linked.push(file);
            bytes
        });
        self.linked.extend(linked);
    }

    /// Loads the images of `img` elements whose `src` isn't loaded yet, as [`Document::load_images`] does, from
    /// `read`, which returns an image file's bytes from its `src` or why it can't: for a host that keeps its files
    /// somewhere other than a directory.
    pub fn load_images_with(&mut self, mut read: impl FnMut(&str) -> Result<Vec<u8>, String>) {
        for (src, source, span) in self.image_sites() {
            let result = read(&src).and_then(|bytes| self.load_image(&src, &bytes).map_err(|e| e.to_string()));
            if let Err(e) = result {
                self.parse_diagnostics.push(Diagnostic::error(
                    "missing-image",
                    source,
                    span,
                    format!("can't load the image `{src}`: {e}"),
                ));
            }
        }
    }

    /// The images [`Document::load_images_with`] would read now: those `img` elements' `src` and the sheets'
    /// and inline styles' `url()` name that aren't loaded yet, each once, without the `#xywh=` fragments. For a
    /// host that reads them in its own time and hands each to [`Document::load_image`] as it comes.
    pub fn wanted_images(&self) -> Vec<String> {
        self.image_sites().into_iter().map(|(src, ..)| src).collect()
    }

    /// The `href`s of the `link` elements whose style sheets [`Document::load_links_with`] would read now: those
    /// not loaded yet, in page order.
    pub fn wanted_stylesheets(&self) -> Vec<String> {
        self.pending_links
            .iter()
            .filter(|l| self.tree.get(l.node).is_some())
            .map(|l| l.href.clone())
            .collect()
    }

    /// Each image not loaded yet, with where it's first named.
    fn image_sites(&self) -> Vec<(String, SourceId, Span)> {
        let mut srcs: Vec<(String, SourceId, Span)> = Vec::new();
        self.image_uses(&mut |src, source, span, _| {
            if !self.media.sources.contains_key(src)
                && !self.media.pictures.contains_key(src)
                && !srcs.iter().any(|(s, ..)| s == src)
            {
                srcs.push((src.to_string(), source, span));
            }
        });
        srcs
    }

    /// Calls `f` with every image file the page names (without its `#` fragment), where, and whether a border image
    /// names it. The image files of the animations `lottie` elements play are named beside the animation's own.
    fn image_uses(&self, f: &mut dyn FnMut(&str, SourceId, Span, bool)) {
        let mut want = |src: &str, source, span, border| {
            f(src.split_once('#').map_or(src, |(file, _)| file), source, span, border)
        };
        for n in self.lotties() {
            let Some(src) = self.attr(n, "src") else { continue };
            let Some(anim) = self.media.animations.get(src) else {
                continue;
            };
            for file in anim.image_files() {
                want(&animation_image(src, file), self.page, self.tree.node(n).span, false);
            }
        }
        for &n in &self.imgs {
            if let Some(src) = self.attr(n, "src") {
                want(src, self.page, self.tree.node(n).span, false);
            }
        }
        // Background, border and list marker images, in the sheets (whether a rule matches yet or not) and in inline styles.
        let urls = |decls: &[sprig_style::sheet::Declaration], want: &mut dyn FnMut(&str, Span, bool)| {
            for d in decls {
                match &d.decl {
                    Decl::BackgroundImage(Some(layers)) => {
                        for layer in layers.iter() {
                            if let BgImage::Url(src) = layer {
                                want(src, d.span, false);
                            }
                        }
                    }
                    Decl::BorderImageSource(Some(BgImage::Url(src))) => want(src, d.span, true),
                    Decl::ListStyleImage(Some(BgImage::Url(src))) => want(src, d.span, false),
                    _ => {}
                }
            }
        };
        for sheet in &self.sheets {
            for rule in &sheet.rules {
                urls(&rule.declarations, &mut |src, span, border| {
                    want(src, sheet.source, span, border)
                });
            }
        }
        if let Some(style) = self.atoms.get("style") {
            for n in self.tree.descendants(self.tree.root()) {
                let Some(text) = self
                    .tree
                    .element(n)
                    .and_then(|e| e.attr(style))
                    .map(|a| a.value.as_str())
                else {
                    continue;
                };
                if text.contains("url(") {
                    let decls = sprig_style::parse_inline(text, self.page, 0, &mut Vec::new());
                    let span = self.tree.node(n).span;
                    urls(&decls, &mut |src, _, border| want(src, self.page, span, border));
                }
            }
        }
    }

    /// Loads (or replaces) the image that `img` elements with `src`, and backgrounds with `url(src)`, show, from an
    /// image file's bytes, in any format [`sprig_image::Image::decode`] reads, or an SVG file, drawn as the shapes
    /// it is at whatever size it's shown. What an SVG file has that Sprig doesn't draw, and an animation's frames
    /// after its first, are warnings where it's named.
    pub fn load_image(&mut self, src: &str, bytes: &[u8]) -> Result<(), sprig_image::Error> {
        if svg_image::is_svg(bytes) {
            let text = String::from_utf8_lossy(bytes);
            let picture = svg_image::picture(src, &text)?;
            for w in &picture.warnings {
                self.warn_where_named(
                    src,
                    false,
                    "svg-image",
                    format!("the SVG image `{src}` has what Sprig doesn't draw: {w}"),
                );
            }
            let message = format!("a border image doesn't draw the SVG file `{src}` yet; use a PNG, or a gradient");
            self.warn_where_named(src, true, "svg-image", message);
            self.set_picture(src, Arc::new(picture));
            return Ok(());
        }
        let image = sprig_image::Image::decode(bytes)?;
        if image.is_animated() {
            let message = format!("`{src}` is an animation; Sprig shows its first frame");
            self.warn_where_named(src, false, "animated-image", message);
        }
        self.set_image(src, Arc::new(image));
        Ok(())
    }

    /// Warns, once however often the file is loaded, where the page first names image file `src`, or with
    /// `borders`, at each border image that names it.
    fn warn_where_named(&mut self, src: &str, borders: bool, code: &'static str, message: String) {
        let mut sites = Vec::new();
        self.image_uses(&mut |s, source, span, border| {
            if s == src && (border || !borders) && (borders || sites.is_empty()) {
                sites.push((source, span));
            }
        });
        if sites.is_empty() && !borders {
            sites.push((self.page, Span::new(0, 0)));
        }
        for (source, span) in sites {
            let d = Diagnostic::warning(code, source, span, message.clone());
            if !self.parse_diagnostics.contains(&d) {
                self.parse_diagnostics.push(d);
            }
        }
    }

    /// Sets (or replaces) the image that `img` elements with `src`, and backgrounds, border images and list markers with
    /// `url(src)`, show: one decoded already, or made from pixels ([`sprig_image::Image::from_rgba8`]), or shared
    /// with other documents. Addresses that add a `#xywh=` fragment to `src` show regions of it.
    pub fn set_image(&mut self, src: &str, image: Arc<sprig_image::Image>) {
        self.set_animation_images(src, &image);
        let picture = self.media.pictures.remove(src);
        let before = self.media.sources.insert(src.to_string(), image);
        if picture.is_some() || before.is_none_or(|b| !Arc::ptr_eq(&b, &self.media.sources[src])) {
            self.find_shown();
            self.repaint_backgrounds(src);
        }
    }

    /// Forgets the image `img` elements with `src`, and backgrounds with `url(src)`, show: they're empty until
    /// it's set again.
    pub fn remove_image(&mut self, src: &str) {
        let picture = self.media.pictures.remove(src);
        if self.media.sources.remove(src).is_some() || picture.is_some() {
            self.find_shown();
            self.repaint_backgrounds(src);
        }
    }

    /// Gives the animations whose image layers show image file `src` its pixels, and repaints the `lottie` elements
    /// that play them.
    fn set_animation_images(&mut self, src: &str, image: &Arc<sprig_image::Image>) {
        let mut changed = Vec::new();
        for (anim_src, anim) in &mut self.media.animations {
            let files: Vec<String> = anim
                .image_files()
                .into_iter()
                .filter(|f| animation_image(anim_src, f) == src)
                .map(str::to_string)
                .collect();
            if !files.is_empty() {
                let anim = Arc::make_mut(anim);
                for file in &files {
                    anim.set_image(file, Arc::clone(image));
                }
                changed.push(anim_src.clone());
            }
        }
        if changed.is_empty() {
            return;
        }
        for anim_src in changed {
            let nodes: Vec<NodeId> = self
                .lotties()
                .filter(|&n| self.attr(n, "src") == Some(&anim_src))
                .collect();
            self.svgs_changed.extend(nodes);
        }
        self.find_playing();
    }

    /// Repaints the boxes whose background or border image shows the image `src` names (or a region of it), at
    /// the next update.
    pub(crate) fn repaint_backgrounds(&mut self, src: &str) {
        let Some((frame, _)) = &self.current else {
            return;
        };
        let styles = &frame.styles;
        let names = |u: &str| u == src || u.split_once('#').is_some_and(|(file, _)| file == src);
        let shows = |n: NodeId| {
            styles.get(n).is_some_and(|s| {
                s.background_image
                    .as_ref()
                    .is_some_and(|l| l.iter().any(|l| matches!(l, BgImage::Url(u) if names(u))))
                    || s.border_image.as_ref().and_then(|b| b.url()).is_some_and(names)
            })
        };
        let nodes = self.tree.descendants(self.tree.root()).filter(|&n| shows(n));
        self.repainted.extend(nodes);
        // Markers can change between text and image, or change natural size. Re-enter generated
        // content through the normal style/layout path, including images that were missing before.
        let mut markers = Vec::new();
        let uses_marker = |n: NodeId| {
            styles.get(n).is_some_and(|s| {
                s.display.is_list_item() && matches!(s.list_style_image.as_deref(), Some(BgImage::Url(u)) if names(u))
            })
        };
        for owner in self.tree.generated_owners() {
            for generated in self.tree.generated(owner).into_iter().flatten() {
                if uses_marker(generated) {
                    markers.push(self.tree.outside_generated(generated));
                }
                self.repainted
                    .extend(self.tree.descendants(generated).filter(|&n| shows(n)));
            }
        }
        for n in self.tree.descendants(self.tree.root()) {
            if uses_marker(n) {
                markers.push(n);
            }
        }
        markers.sort_unstable();
        markers.dedup();
        for n in markers {
            self.history.cause(n, RestyleCause::ImageLoaded);
            self.queue_restyle(n, false);
        }
    }

    /// Finds again the image each `img` element shows, for paint and layout (see [`Media::images`]): those whose
    /// image changed are laid out and painted again, sized by their new image's natural size.
    pub(crate) fn find_shown(&mut self) {
        let Some(src) = self.atoms.get("src") else {
            return;
        };
        let mut shown = std::mem::take(&mut self.media.images);
        let before = std::mem::take(&mut shown);
        for &n in &self.imgs {
            let sprite = self
                .tree
                .element(n)
                .and_then(|e| e.attr(src))
                .and_then(|s| self.media.sprite(s.value.as_str()));
            if let Some(sprite) = sprite {
                shown.insert(n, sprite);
            }
        }
        let sizes = self.current.as_mut().map(|c| &mut c.0.styles.natural_sizes);
        let mut changed: Vec<NodeId> = Vec::new();
        for (&n, image) in &shown {
            if before.get(&n).is_none_or(|b| b != image) {
                changed.push(n);
            }
        }
        changed.extend(before.keys().filter(|n| !shown.contains_key(n)));
        if let Some(sizes) = sizes {
            for &n in &changed {
                match shown.get(&n) {
                    Some(image) => sizes.insert(n, natural_size(image)),
                    None => sizes.remove(&n),
                };
            }
        }
        for &n in &changed {
            self.svgs_changed.push(n);
            self.texts_changed.push(n);
        }
        self.media.images = shown;
    }
}

impl Document {
    /// Loads `<link rel="stylesheet">` targets relative to `dir`, reporting the ones that can't be read.
    pub fn load_links(&mut self, dir: &Path) {
        let mut linked = Vec::new();
        self.load_links_with(|href| {
            let file: PathBuf = dir.join(href);
            let css = std::fs::read_to_string(&file).map_err(|e| e.to_string());
            let name = file.display().to_string();
            linked.push(file);
            css.map(|css| (name, css))
        });
        self.linked.extend(linked);
    }

    /// Loads the style sheets that `link` elements name, as [`Document::load_links`] does, from `read`, which
    /// returns a sheet's name (what its diagnostics call it) and text from its `href`, or why it can't: for a
    /// host that keeps its files somewhere other than a directory.
    pub fn load_links_with(&mut self, mut read: impl FnMut(&str) -> Result<(String, String), String>) {
        // In the page's order among its `<style>` blocks (after the user agent's sheet), not after them all.
        for link in std::mem::take(&mut self.pending_links) {
            if self.tree.get(link.node).is_none() {
                continue;
            }
            match read(&link.href) {
                Ok((name, css)) => {
                    self.put_stylesheet(&name, &css, Some(link.node), Origin::Author);
                }
                Err(e) => self.parse_diagnostics.push(Diagnostic::error(
                    "missing-stylesheet",
                    self.page,
                    link.span,
                    format!("can't read the style sheet `{}`: {e}", link.href),
                )),
            }
        }
    }

    /// Adds an author style sheet, or replaces every occurrence already loaded under `name`.
    /// Linked occurrences retain their individual media conditions and document order.
    pub fn set_stylesheet(&mut self, name: &str, css: &str) {
        self.set_stylesheet_with_origin(name, css, Origin::Author);
    }

    /// Adds or replaces a named sheet with an explicit cascade origin. Normal author rules beat
    /// user rules, which beat user-agent rules; important declarations reverse that order.
    /// Replacing a sheet may change its origin. Linked and markup sheets remain author-origin.
    pub fn set_stylesheet_with_origin(&mut self, name: &str, css: &str, origin: Origin) {
        self.put_stylesheet(name, css, None, origin);
    }

    /// Whether a style sheet was added under `name`, through a stylesheet setter or a `link`.
    pub fn has_stylesheet(&self, name: &str) -> bool {
        self.sheet_info.iter().any(|s| s.name == name)
    }

    /// The style sheet and animation files the page links to, whether or not they could be read: what a live host watches,
    /// along with the page.
    pub fn linked_files(&self) -> &[PathBuf] {
        &self.linked
    }

    /// Adds a font face for `font-family: <family>`.
    pub fn add_font(&mut self, family: &str, data: Vec<u8>, info: FaceInfo) -> bool {
        self.current = None;
        let added = self.engine.add_face(family, data, info).is_some();
        if added {
            self.set_animation_fonts();
        }
        added
    }

    /// Sets the text of animations in fonts their files carry no glyphs for again, in the fonts the page has now,
    /// and repaints the `lottie` elements that play them.
    fn set_animation_fonts(&mut self) {
        let mut changed = Vec::new();
        for (src, anim) in &mut self.media.animations {
            if anim.uses_fonts() {
                Arc::make_mut(anim).set_fonts(&mut self.engine);
                changed.push(src.clone());
            }
        }
        if changed.is_empty() {
            return;
        }
        for src in changed {
            let nodes: Vec<NodeId> = self.lotties().filter(|&n| self.attr(n, "src") == Some(&src)).collect();
            self.svgs_changed.extend(nodes);
        }
        self.find_playing();
    }

    /// Whether font families are also looked for among the fonts installed on the machine, as a browser looks for
    /// them, with the platform's fallback fonts for characters the chosen font lacks. Off by default, so every
    /// machine draws a page the same way; see [`TextEngine::set_system_fonts`].
    pub fn set_system_fonts(&mut self, on: bool) {
        if self.engine.system_fonts() != on {
            self.current = None;
            self.engine.set_system_fonts(on);
            self.set_animation_fonts();
        }
    }

    /// Takes back the ranges a [`Damage::Paint`] handed out, once drawn, for the next update to fill rather
    /// than allocate its own: a host that gives them back makes no allocation for them frame to frame.
    pub fn give_back(&mut self, ranges: Vec<Range<usize>>) {
        if let Some((_, index)) = &mut self.current {
            index.give_back(ranges);
        }
    }

    /// Takes back what a [`Damage::Splice`] handed out, as [`Document::give_back`] does ranges.
    pub fn give_back_splice(&mut self, splice: Splice) {
        if let Some((_, index)) = &mut self.current {
            index.give_back_splice(splice);
        }
    }

    /// Takes back whatever `damage` handed out ([`Document::give_back`], [`Document::give_back_splice`]).
    pub fn give_back_damage(&mut self, damage: Damage) {
        match damage {
            Damage::Paint(ranges) => self.give_back(ranges),
            Damage::Splice(splice) => self.give_back_splice(splice),
            Damage::None | Damage::Full => {}
        }
    }

    /// Shared scheduler for eligible text batches. Clone it to share across documents.
    pub fn jobs(&self) -> &Pool {
        self.layouter.jobs()
    }

    /// What the document splits big batches of work across threads with (a thousand texts changing at once, a
    /// first layout): rayon's global pool by default (feature `threads`), or your engine's own job system, or
    /// [`Pool::serial`] to keep everything on the thread that updates the document. Small changes run on that
    /// thread whatever this is.
    pub fn set_jobs(&mut self, jobs: Pool) {
        self.layouter.set_jobs(jobs);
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
            all.extend(s.media_diagnostics.iter().cloned());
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
}

/// The address of image file `file`, which the animation at `src` names, relative to it: beside it, unless it's a
/// full address or a path from the root.
fn animation_image(src: &str, file: &str) -> String {
    if file.contains("://") || file.starts_with('/') || file.starts_with("data:") {
        return file.to_string();
    }
    match src.rfind(['/', '\\']) {
        Some(k) => format!("{}{file}", &src[..=k]),
        None => file.to_string(),
    }
}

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
            domain: None,
            fields: Default::default(),
            controls: Default::default(),
            selects: Default::default(),
            input: Default::default(),
            events: Default::default(),
            drags: Default::default(),
            density: Default::default(),
            animating: Default::default(),
            selections: Default::default(),
            clipboard: None,
        };
        if read_fields {
            doc.find_fields(doc.tree.root(), true);
        }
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
            let result = read(&src).and_then(|json| self.set_animation(&src, &json));
            match result {
                Ok(warnings) => self.parse_diagnostics.extend(warnings.iter().map(|w| {
                    Diagnostic::warning(
                        "lottie-unsupported",
                        self.page,
                        span,
                        format!("the animation `{src}` uses what Sprig doesn't draw: {w}"),
                    )
                })),
                Err(e) => self.parse_diagnostics.push(Diagnostic::error(
                    "missing-animation",
                    self.page,
                    span,
                    format!("can't load the animation `{src}`: {e}"),
                )),
            }
        }
    }

    /// Loads (or replaces) the Lottie animation that `lottie` elements with `src` play, from its JSON. Returns
    /// what the file uses that isn't drawn.
    pub fn set_animation(&mut self, src: &str, json: &str) -> Result<Vec<String>, String> {
        let anim = Animation::parse(json)?;
        let warnings = anim.warnings.clone();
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
        let mut srcs: Vec<(String, SourceId, Span)> = Vec::new();
        let mut want = |src: &str, source, span| {
            let src = src.split_once('#').map_or(src, |(file, _)| file);
            if !self.media.sources.contains_key(src) && !srcs.iter().any(|(s, ..)| s == src) {
                srcs.push((src.to_string(), source, span));
            }
        };
        for &n in &self.imgs {
            if let Some(src) = self.attr(n, "src") {
                want(src, self.page, self.tree.node(n).span);
            }
        }
        // Background images, in the sheets (whether a rule matches yet or not) and in inline styles.
        let urls = |decls: &[sprig_style::sheet::Declaration], want: &mut dyn FnMut(&str, Span)| {
            for d in decls {
                match &d.decl {
                    Decl::BackgroundImage(Some(layers)) => {
                        for layer in layers.iter() {
                            if let BgImage::Url(src) = layer {
                                want(src, d.span);
                            }
                        }
                    }
                    Decl::BorderImageSource(Some(BgImage::Url(src))) => want(src, d.span),
                    _ => {}
                }
            }
        };
        for sheet in &self.sheets {
            for rule in &sheet.rules {
                urls(&rule.declarations, &mut |src, span| want(src, sheet.source, span));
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
                    urls(&decls, &mut |src, _| want(src, self.page, span));
                }
            }
        }
        for (src, source, span) in srcs {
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

    /// Loads (or replaces) the image that `img` elements with `src`, and backgrounds with `url(src)`, show, from an
    /// image file's bytes, in any format [`sprig_image::Image::decode`] reads.
    pub fn load_image(&mut self, src: &str, bytes: &[u8]) -> Result<(), sprig_image::Error> {
        let image = sprig_image::Image::decode(bytes)?;
        self.set_image(src, Arc::new(image));
        Ok(())
    }

    /// Sets (or replaces) the image that `img` elements with `src`, and backgrounds and border images with
    /// `url(src)`, show: one decoded already, or made from pixels ([`sprig_image::Image::from_rgba8`]), or shared
    /// with other documents. Addresses that add a `#xywh=` fragment to `src` show regions of it.
    pub fn set_image(&mut self, src: &str, image: Arc<sprig_image::Image>) {
        let before = self.media.sources.insert(src.to_string(), image);
        if before.is_none_or(|b| !Arc::ptr_eq(&b, &self.media.sources[src])) {
            self.find_shown();
            self.repaint_backgrounds(src);
        }
    }

    /// Forgets the image `img` elements with `src`, and backgrounds with `url(src)`, show: they're empty until
    /// it's set again.
    pub fn remove_image(&mut self, src: &str) {
        if self.media.sources.remove(src).is_some() {
            self.find_shown();
            self.repaint_backgrounds(src);
        }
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
        let mut loaded = 0;
        for link in std::mem::take(&mut self.pending_links) {
            match read(&link.href) {
                Ok((name, css)) => {
                    self.put_stylesheet(&name, &css, Some(1 + link.after_blocks + loaded));
                    loaded += 1;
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

    /// Adds an author style sheet, or replaces the one already added under `name`: the way to live-update
    /// styles.
    pub fn set_stylesheet(&mut self, name: &str, css: &str) {
        self.put_stylesheet(name, css, None);
    }

    /// As [`Document::set_stylesheet`], a new sheet going at `at` among the sheets (the end without one).
    fn put_stylesheet(&mut self, name: &str, css: &str, at: Option<usize>) {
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
                let at = at.unwrap_or(self.sheets.len()).min(self.sheets.len());
                self.sheets.insert(at, sheet);
                self.sheet_info.insert(at, info);
            }
        }
        self.index = None;
    }

    /// Whether an author style sheet was added under `name`, by [`Document::set_stylesheet`] or a `link`.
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
        self.engine.add_face(family, data, info).is_some()
    }

    /// Whether font families are also looked for among the fonts installed on the machine, as a browser looks for
    /// them, with the platform's fallback fonts for characters the chosen font lacks. Off by default, so every
    /// machine draws a page the same way; see [`TextEngine::set_system_fonts`].
    pub fn set_system_fonts(&mut self, on: bool) {
        if self.engine.system_fonts() != on {
            self.current = None;
            self.engine.set_system_fonts(on);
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

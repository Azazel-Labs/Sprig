//! Fonts: registered and system faces, choosing one for a family, fallbacks, instances and metrics.

use super::*;

impl TextEngine {
    /// Registers a font file under a family name. Returns its face index, or `None` if it isn't a font.
    pub fn add_face(&mut self, family: &str, data: Vec<u8>, info: FaceInfo) -> Option<usize> {
        let data = Arc::new(data);
        // Check it parses before keeping it.
        ShapingFont::new(u32::MAX, data.clone(), 0)?;
        // A family may now have a better face.
        self.chosen.clear();
        self.faces.push(Face {
            family: family.trim().to_ascii_lowercase(),
            data,
            index: 0,
            info,
            system: false,
        });
        Some(self.faces.len() - 1)
    }

    /// Whether families no font was added for are looked for among the fonts installed on the machine, as a
    /// browser looks for them. Off, the default, every machine draws a page the same way: generic families and
    /// the usual system font names are the built-in Inter, and other families fall back to it. On:
    ///
    /// - a family is the installed font of that name (any case, any of its localized names), its faces matched by
    ///   weight and style; the first family in a list that's installed is chosen;
    /// - `sans-serif`, `serif`, `monospace`, `system-ui` (and `-apple-system` on macOS) are the platform's
    ///   defaults for them, and a list with none installed falls back to Inter;
    /// - characters neither the chosen font nor Inter has are drawn from the platform's fallback fonts (CJK,
    ///   symbols and other scripts), loaded the first time a page needs them.
    ///
    /// The font directories are read once, the first time a family is looked for, and a family's files when it's
    /// first used. Fonts added with [`TextEngine::add_face`] come first either way.
    pub fn set_system_fonts(&mut self, on: bool) {
        if self.system_fonts == on {
            return;
        }
        self.system_fonts = on;
        // What was chosen and shaped may change.
        self.chosen.clear();
        self.shaped.clear();
        self.entries.clear();
        self.free_entries.clear();
    }

    /// Whether installed fonts are used: see [`TextEngine::set_system_fonts`].
    pub fn system_fonts(&self) -> bool {
        self.system_fonts
    }

    /// The font for the first family in `families` that's registered (generic names fall back to the built-in),
    /// at the nearest weight, italic if asked and available.
    pub fn choose(&mut self, families: &[Arc<str>], weight: u16, italic: bool) -> FontChoice {
        let same = |k: &[Arc<str>]| {
            k.len() == families.len() && k.iter().zip(families).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
        };
        if let Some(c) = self
            .chosen
            .iter()
            .rev()
            .find(|c| c.weight == weight && c.italic == italic && same(&c.families))
        {
            return c.choice;
        }
        let choice = self.choose_uncached(families, weight, italic);
        if self.chosen.len() == CHOSEN_KEPT {
            self.chosen.remove(0);
        }
        self.chosen.push(Chosen {
            families: families.into(),
            weight,
            italic,
            choice,
        });
        choice
    }

    pub(crate) fn choose_uncached(&mut self, families: &[Arc<str>], weight: u16, italic: bool) -> FontChoice {
        let face = if self.system_fonts {
            families
                .iter()
                .find_map(|f| {
                    let f = f.trim();
                    self.registered_face(f, weight, italic)
                        .or_else(|| self.system_face(f, weight, italic))
                })
                .or_else(|| self.registered_face("inter", weight, italic))
        } else {
            families
                .iter()
                .find_map(|f| self.best_face(f.trim(), weight, italic))
                .or_else(|| self.best_face("inter", weight, italic))
        };
        let face = face.unwrap_or(self.builtin);
        let synthetic_italic = italic && !self.faces[face].info.italic;
        let w = match self.faces[face].info.variable_weight {
            Some((lo, hi)) => weight.clamp(lo, hi),
            None => self.faces[face].info.weight,
        };
        FontChoice {
            font: self.instance(face, w),
            synthetic_italic,
        }
    }

    /// The best face of `family` (any case: names are stored lowercase), generic names standing for the built-in
    /// font when no face of theirs was added.
    pub(crate) fn best_face(&self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let generic = GENERIC.iter().any(|g| g.eq_ignore_ascii_case(family));
        let family = if generic && self.registered_face(family, weight, italic).is_none() {
            "inter"
        } else {
            family
        };
        self.registered_face(family, weight, italic)
    }

    /// The best face of `family` the engine has, by style and then weight: added or built in, or, when it has
    /// none of those and installed fonts are used, installed. As a page's own fonts hide a browser's installed
    /// ones of the same name, a family the host added faces to is those faces alone.
    pub(crate) fn registered_face(&self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let best = |system: bool| {
            self.faces
                .iter()
                .enumerate()
                .filter(|(_, f)| f.system == system && f.family.eq_ignore_ascii_case(family))
                .min_by_key(|(_, f)| {
                    let w = match f.info.variable_weight {
                        Some((lo, hi)) => weight.clamp(lo, hi),
                        None => f.info.weight,
                    };
                    (u32::from(f.info.italic != italic) * 10_000) + u32::from(w.abs_diff(weight))
                })
                .map(|(i, _)| i)
        };
        best(false).or_else(|| if self.system_fonts { best(true) } else { None })
    }

    /// The best installed face of `family`, or of the platform's fonts for it when it's a generic family.
    pub(crate) fn system_face(&mut self, family: &str, weight: u16, italic: bool) -> Option<usize> {
        let family = family.to_lowercase();
        let names = match platform_families(&family) {
            Some(names) => names,
            None => &[family.as_str()][..],
        };
        names.iter().find_map(|name| {
            self.load_system(name)
                .then(|| self.registered_face(name, weight, italic))?
        })
    }

    /// Adds the installed faces of `family` (lowercase), once; whether it has any.
    pub(crate) fn load_system(&mut self, family: &str) -> bool {
        if let Some(&found) = self.looked_up.get(family) {
            return found;
        }
        let mut files: Vec<(&std::path::Path, Arc<Vec<u8>>)> = Vec::new();
        let mut found = false;
        let installed = self.installed.unwrap_or_else(system::Fonts::installed);
        for face in installed.faces(family) {
            let data = match files.iter().find(|(p, _)| *p == face.path) {
                Some((_, data)) => data.clone(),
                None => {
                    let Ok(bytes) = std::fs::read(&face.path) else { continue };
                    let data = Arc::new(bytes);
                    files.push((&face.path, data.clone()));
                    data
                }
            };
            if ShapingFont::new(u32::MAX, data.clone(), face.index).is_none() {
                continue;
            }
            self.faces.push(Face {
                family: family.to_string(),
                data,
                index: face.index,
                info: face.info,
                system: true,
            });
            found = true;
        }
        self.looked_up.insert(family.to_string(), found);
        found
    }

    /// The fallback fonts, in the platform's order, that have characters of `text` no font in `ids` nor the
    /// built-in has; loads more of them as needed. Empty when every character is covered.
    pub(crate) fn fallbacks_for(&mut self, text: &str, ids: &[FontId]) -> Vec<FontId> {
        let builtin = self.instance(self.builtin, 400);
        let mut missing: Vec<char> = Vec::new();
        for c in text.chars() {
            if c.is_control() || c.is_whitespace() || invisible(c) || missing.contains(&c) {
                continue;
            }
            if !ids
                .iter()
                .chain([&builtin])
                .any(|f| self.fonts[f.0 as usize].has_glyph(c))
            {
                missing.push(c);
            }
        }
        let mut extra = Vec::new();
        let mut i = 0;
        while !missing.is_empty() {
            let font = match self.fallback_fonts.get(i) {
                Some(&f) => f,
                None => match self.next_fallback() {
                    Some(f) => f,
                    None => break,
                },
            };
            i += 1;
            let f = &self.fonts[font.0 as usize];
            let before = missing.len();
            missing.retain(|&c| !f.has_glyph(c));
            if missing.len() < before {
                extra.push(font);
            }
        }
        extra
    }

    /// Loads the next of the platform's fallback fonts that's installed.
    pub(crate) fn next_fallback(&mut self) -> Option<FontId> {
        let families = fallback_families();
        while let Some(name) = families.get(self.fallbacks_tried) {
            self.fallbacks_tried += 1;
            if self.load_system(name)
                && let Some(face) = self.registered_face(name, 400, false)
            {
                let font = self.instance(face, 400);
                self.fallback_fonts.push(font);
                return Some(font);
            }
        }
        None
    }

    pub(crate) fn instance(&mut self, face: usize, weight: u16) -> FontId {
        if let Some(&id) = self.instances.get(&(face, weight)) {
            return id;
        }
        let id = FontId(self.fonts.len() as u32);
        let f = &self.faces[face];
        let mut font = ShapingFont::new(id.0, f.data.clone(), f.index).expect("checked when added");
        let wght = f.info.variable_weight.map(|_| f32::from(weight));
        if let Some(w) = wght {
            font = font.with_variations(id.0, &[("wght", w)]);
        }
        self.glyphs.push(GlyphFont::new(f.data.clone(), f.index, wght));
        self.fonts.push(font);
        self.instances.insert((face, weight), id);
        id
    }

    /// Ascender, descender (positive, below the baseline) and line height, in em.
    pub fn metrics(&self, font: FontId) -> (f32, f32, f32) {
        let m = self.fonts[font.0 as usize].metrics();
        (m.ascender as f32, -m.descender as f32, m.line_height as f32)
    }

    /// Where a font's underline goes and how thick it is, in em: its center above the baseline (negative,
    /// below it) and its thickness, from the font's `post` table.
    pub fn underline(&self, font: FontId) -> (f32, f32) {
        let m = self.fonts[font.0 as usize].metrics();
        (m.underline_y as f32, m.underline_thickness as f32)
    }
}

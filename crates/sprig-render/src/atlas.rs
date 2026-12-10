//! The atlases: glyph and image texels packed into pages, with budgets and eviction.

use super::*;

/// Where a glyph's mask is in the atlas, in the forms instances take it: worked out once when the mask is put in,
/// rather than for every glyph drawn with it.
#[derive(Clone, Copy)]
pub(crate) struct AtlasSlot {
    /// Top-left texel in the atlas, x in the low half and y in the high (an instance's `more`).
    pub(crate) uv: u32,
    /// The mask's offset from the snapped origin, and size, in pixels.
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl AtlasSlot {
    /// Its top-left texel.
    pub(crate) fn u(&self) -> u32 {
        self.uv & 0xffff
    }

    pub(crate) fn v(&self) -> u32 {
        self.uv >> 16
    }
}

/// A glyph's distance field as an image for the image atlas (none for a glyph without an outline), and its
/// top-left corner in texels from the glyph's origin (see [`sprig_text::GlyphField`]).
pub(crate) struct FieldImage {
    pub(crate) image: Option<Arc<Image>>,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

/// Where a glyph's distance field is in the image atlas: its top-left texel (u in the low half, v in the high),
/// its size in texels, width in the low half, and its corner from the glyph's origin, in texels.
#[derive(Clone, Copy)]
pub(crate) struct FieldSlot {
    pub(crate) uv: u32,
    pub(crate) size: u32,
    pub(crate) x: i32,
    pub(crate) y: i32,
}

/// A glyph mask's font, glyph, size, subpixel offset, skew and blur.
pub(crate) type GlyphKey = (FontId, u32, u32, u8, u32, u32);

/// A glyph [`Atlas::recent`] holds, and its slot.
pub(crate) type Recent = (GlyphKey, Option<AtlasSlot>);

/// A run's font, size, skew and blur: what its glyphs share.
pub(crate) type FaceKey = (FontId, u32, u32, u32);

/// The glyph ids a page of a face's dense table holds, each at four subpixel offsets.
pub(crate) const DENSE: usize = 128;

/// A page of a face's slots by glyph id and subpixel offset: `None` until the glyph is looked up.
pub(crate) type Dense = Box<[Option<Option<AtlasSlot>>; DENSE * 4]>;

/// A page with no slots, for [`known_glyphs`] to start from.
pub(crate) static NO_PAGE: [Option<Option<AtlasSlot>>; DENSE * 4] = [None; DENSE * 4];

/// A face's pages, by glyph id / [`DENSE`], made when a run first draws a glyph in them: a page's text uses a
/// few pages of its fonts' glyphs, wherever the font puts them.
pub(crate) type Pages = Vec<Option<Dense>>;

/// The pages a face may have: glyph ids past them go through the shared maps.
pub(crate) const PAGES: usize = 512;

/// How many glyphs [`Atlas::recent`] holds.
pub(crate) const RECENT: usize = 256;

/// How many paths [`Atlas::recent_paths`] holds.
pub(crate) const RECENT_PATHS: usize = 4;

/// Where a glyph goes in [`Atlas::recent`].
pub(crate) fn recent_slot(key: &GlyphKey) -> usize {
    let (_, glyph, size, sub, skew, blur) = *key;
    let h =
        (glyph.wrapping_mul(4) | u32::from(sub)) ^ size.rotate_right(13) ^ skew.rotate_right(7) ^ blur.rotate_right(19);
    h.wrapping_mul(0x9e37_79b9) as usize >> 24 & (RECENT - 1)
}

/// Side of an atlas page, in texels: masks are packed on shelves within a page, a mask bigger than one takes a block
/// of them, and pages are what the atlas lets go of when it's full at its limit (see [`Atlas::evict`]).
pub(crate) const PAGE: u32 = 256;

/// The faces whose tables [`Atlas::dense`] keeps from one build to the next: past this many, a build starts them
/// again (they're a cache of [`Atlas::slots`], so nothing is rasterized again for it).
pub(crate) const FACES: usize = 256;

/// What a page of the atlas holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PageUse {
    Free,
    /// Shelves of masks of a [`Class`].
    Shelves(Class),
    /// Part of one mask bigger than a page, whose block's top-left page is `head`.
    Block {
        head: u32,
        class: Class,
    },
}

/// Masks likely to stay (glyphs, and paths a full build draws) or not (paths an animation's patch draws for the first
/// time): kept on pages of their own, so an animation's leave whole pages behind when it moves on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Class {
    Stable = 0,
    Churn = 1,
}

#[derive(Clone, Copy)]
pub(crate) struct Page {
    pub(crate) used: PageUse,
    /// The last build that put a mask on it or drew one from it, as far as is known (see [`Atlas::evict`]).
    pub(crate) stamp: u32,
}

pub(crate) const FREE_PAGE: Page = Page {
    used: PageUse::Free,
    stamp: 0,
};

/// The page a class's masks are being packed on: its index, and its shelf being filled (top, height, next free x),
/// in texels from the page's corner.
#[derive(Clone, Copy, Default)]
pub(crate) struct Shelf {
    pub(crate) page: Option<u32>,
    pub(crate) y: u32,
    pub(crate) h: u32,
    pub(crate) x: u32,
}

/// How full the atlas of glyph and path masks is, and what it has let go of (see [`RenderCore::atlas_stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtlasStats {
    /// Its texture's side, in texels (one byte each).
    pub size: u32,
    /// The side it may grow to: the budget's, or the backend's largest texture if that's less.
    pub limit: u32,
    /// Its pages, [`ATLAS_PAGE`] texels square, and how many hold masks.
    pub pages: u32,
    pub used_pages: u32,
    /// The glyph and path masks it holds.
    pub masks: usize,
    /// Pages let go of to make room at its limit, since it was made.
    pub evicted_pages: u64,
    /// Times it was emptied whole: grown, or full at its limit with what one frame draws.
    pub clears: u64,
}

/// Side of an atlas page, in texels: what [`AtlasStats::pages`] counts.
pub const ATLAS_PAGE: u32 = PAGE;

/// A square texture's pages, packed with rectangles: on the shelves of a page, or (bigger than a page) on a block of
/// pages, each [`Class`] on pages of its own, and each page stamped with the last build that used it, for
/// [`Packer::evict`] to let the least recently used go. The glyph atlas's and the image atlas's.
pub(crate) struct Packer {
    /// Its side, in texels: a multiple of [`PAGE`].
    pub(crate) size: u32,
    /// Its pages, row by row, `size / PAGE` to a row.
    pub(crate) pages: Vec<Page>,
    /// Each class's page being packed.
    pub(crate) shelves: [Shelf; 2],
    /// The build being made, counted: what pages are stamped with.
    pub(crate) build: u32,
    /// The pages, across and down, the last rectangle that found no room wanted.
    pub(crate) wanted: (u32, u32),
    /// Scratch for [`Packer::evict`]: the pages let go of, by index.
    pub(crate) gone: Vec<bool>,
    pub(crate) evicted_pages: u64,
}

impl Packer {
    pub(crate) fn new(size: u32) -> Packer {
        let cols = (size / PAGE) as usize;
        Packer {
            size,
            pages: vec![FREE_PAGE; cols * cols],
            shelves: [Shelf::default(); 2],
            build: 0,
            wanted: (1, 1),
            gone: Vec::new(),
            evicted_pages: 0,
        }
    }

    /// Empties it at `size`, keeping its count of builds and of the pages it let go of.
    pub(crate) fn resize(&mut self, size: u32) {
        let cols = (size / PAGE) as usize;
        self.size = size;
        self.pages.clear();
        self.pages.resize(cols * cols, FREE_PAGE);
        self.shelves = [Shelf::default(); 2];
        self.wanted = (1, 1);
    }

    /// Empties it.
    pub(crate) fn clear(&mut self) {
        self.pages.fill(FREE_PAGE);
        self.shelves = [Shelf::default(); 2];
    }

    /// Its pages to a row.
    pub(crate) fn cols(&self) -> u32 {
        self.size / PAGE
    }

    /// The page texel `(u, v)` is on.
    pub(crate) fn page_at(&self, u: u32, v: u32) -> usize {
        ((v / PAGE) * self.cols() + u / PAGE) as usize
    }

    /// The page whose stamp stands for page `at`'s: the head of its block, if it's in one.
    pub(crate) fn head(&self, at: usize) -> usize {
        match self.pages[at].used {
            PageUse::Block { head, .. } => head as usize,
            _ => at,
        }
    }

    /// The pages that hold something.
    pub(crate) fn used_pages(&self) -> usize {
        self.pages.iter().filter(|p| p.used != PageUse::Free).count()
    }

    /// The [`Class::Stable`] pages that hold something.
    pub(crate) fn stable_pages(&self) -> usize {
        let stable = |p: &&Page| {
            matches!(
                p.used,
                PageUse::Shelves(Class::Stable)
                    | PageUse::Block {
                        class: Class::Stable,
                        ..
                    }
            )
        };
        self.pages.iter().filter(stable).count()
    }

    /// Places a `w` by `h` rectangle of `class`, or `None` when there's no room for it: on the shelves of its
    /// class's page, or a new page's, or (bigger than a page) a block of free pages.
    pub(crate) fn allocate(&mut self, w: u32, h: u32, class: Class) -> Option<(u32, u32)> {
        if w > PAGE || h > PAGE {
            let (kw, kh) = (w.div_ceil(PAGE), h.div_ceil(PAGE));
            let Some(head) = self.free_block(kw, kh) else {
                self.wanted = (kw, kh);
                return None;
            };
            let (cols, head32) = (self.cols() as usize, head as u32);
            for row in 0..kh as usize {
                for col in 0..kw as usize {
                    self.pages[head + row * cols + col] = Page {
                        used: PageUse::Block { head: head32, class },
                        stamp: self.build,
                    };
                }
            }
            return Some(self.corner(head));
        }
        let mut s = self.shelves[class as usize];
        if let Some(page) = s.page {
            if s.x + w > PAGE {
                s.y += s.h;
                s.h = 0;
                s.x = 0;
            }
            if s.y + h <= PAGE {
                let (u, v) = self.corner(page as usize);
                let at = (u + s.x, v + s.y);
                s.x += w;
                s.h = s.h.max(h);
                self.shelves[class as usize] = s;
                self.pages[page as usize].stamp = self.build;
                return Some(at);
            }
        }
        let Some(page) = self.free_block(1, 1) else {
            self.wanted = (1, 1);
            return None;
        };
        self.pages[page] = Page {
            used: PageUse::Shelves(class),
            stamp: self.build,
        };
        self.shelves[class as usize] = Shelf {
            page: Some(page as u32),
            y: 0,
            h,
            x: w,
        };
        Some(self.corner(page))
    }

    /// Page `at`'s top-left texel.
    pub(crate) fn corner(&self, at: usize) -> (u32, u32) {
        let cols = self.cols() as usize;
        ((at % cols) as u32 * PAGE, (at / cols) as u32 * PAGE)
    }

    /// The top-left page of the first `kw` by `kh` block of free pages, if there is one.
    pub(crate) fn free_block(&self, kw: u32, kh: u32) -> Option<usize> {
        self.best_block(kw, kh, |p| (p.used == PageUse::Free).then_some(0))
    }

    /// The top-left page of the `kw` by `kh` block every page of which `cost` takes (`None` for one it can't),
    /// whose costliest page costs least: the first such, on a tie.
    pub(crate) fn best_block(&self, kw: u32, kh: u32, cost: impl Fn(&Page) -> Option<u32>) -> Option<usize> {
        let cols = self.cols();
        if kw > cols || kh > cols {
            return None;
        }
        let mut best: Option<(u32, usize)> = None;
        for row in 0..=cols - kh {
            'at: for col in 0..=cols - kw {
                let mut worst = 0;
                for r in row..row + kh {
                    for c in col..col + kw {
                        let at = (r * cols + c) as usize;
                        let Some(k) = cost(&self.pages[self.head(at)]) else {
                            continue 'at;
                        };
                        worst = worst.max(k);
                    }
                }
                let head = (row * cols + col) as usize;
                if worst == 0 {
                    return Some(head);
                }
                if best.is_none_or(|(b, _)| worst < b) {
                    best = Some((worst, head));
                }
            }
        }
        best.map(|(_, head)| head)
    }

    /// Stamps the page texel `uv` (u in the low half, v in the high) is on with this build.
    pub(crate) fn stamp(&mut self, uv: u32) {
        let at = self.page_at(uv & 0xffff, uv >> 16);
        let head = self.head(at);
        self.pages[head].stamp = self.build;
    }

    /// Lets pages go: of those this build hasn't stamped, the least recently stamped first, until a quarter of the
    /// pages are free and there's a block for the rectangle that wanted one. Unless `at_limit`, only
    /// [`Class::Churn`] pages go. Marks those that went in `gone`, and returns how many did.
    pub(crate) fn evict(&mut self, at_limit: bool) -> usize {
        let build = self.build;
        // What letting a page go costs: 0 for a free one, more the more recently it was stamped, and `None` for one
        // that can't go.
        let cost = |p: &Page| -> Option<u32> {
            let class = match p.used {
                PageUse::Free => return Some(0),
                PageUse::Shelves(class) | PageUse::Block { class, .. } => class,
            };
            (p.stamp != build && (at_limit || class == Class::Churn)).then(|| u32::MAX - build.wrapping_sub(p.stamp))
        };
        self.gone.clear();
        self.gone.resize(self.pages.len(), false);
        let mut free = self.pages.iter().filter(|p| p.used == PageUse::Free).count();
        // The oldest first, among heads (a block goes whole).
        let mut old: Vec<(u32, usize)> = (0..self.pages.len())
            .filter(|&at| self.head(at) == at)
            .filter_map(|at| Some((cost(&self.pages[at]).filter(|&c| c > 0)?, at)))
            .collect();
        old.sort_unstable();
        let mut evicted = 0;
        for &(_, head) in &old {
            if free >= self.pages.len() / 4 {
                break;
            }
            let n = self.free_page(head);
            free += n;
            evicted += n;
        }
        let (kw, kh) = self.wanted;
        if self.free_block(kw, kh).is_none()
            && let Some(head) = self.best_block(kw, kh, cost)
        {
            let cols = self.cols() as usize;
            for row in 0..kh as usize {
                for col in 0..kw as usize {
                    let at = self.head(head + row * cols + col);
                    evicted += self.free_page(at);
                }
            }
        }
        if evicted > 0 {
            self.evicted_pages += evicted as u64;
            for s in &mut self.shelves {
                if s.page.is_some_and(|p| self.gone[p as usize]) {
                    *s = Shelf::default();
                }
            }
        }
        evicted
    }

    /// Whether the page texel `uv` is on went in the last [`Packer::evict`].
    pub(crate) fn gone_uv(&self, uv: u32) -> bool {
        self.gone[self.page_at(uv & 0xffff, uv >> 16)]
    }

    /// Lets page `head` go, with the rest of its block if it heads one, marking them in `gone`. Returns how many
    /// pages went.
    pub(crate) fn free_page(&mut self, head: usize) -> usize {
        match self.pages[head].used {
            PageUse::Free => 0,
            PageUse::Shelves(_) => {
                self.pages[head] = FREE_PAGE;
                self.gone[head] = true;
                1
            }
            PageUse::Block { head: h, .. } => {
                let mut n = 0;
                for at in 0..self.pages.len() {
                    if matches!(self.pages[at].used, PageUse::Block { head, .. } if head == h) {
                        self.pages[at] = FREE_PAGE;
                        self.gone[at] = true;
                        n += 1;
                    }
                }
                n
            }
        }
    }
}

/// An image level waiting for a backend to copy it into the image atlas: its pixels are the image's own.
pub(crate) struct ImagePending {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) image: Arc<Image>,
    pub(crate) level: u32,
}

/// The atlas of images (RGBA8, premultiplied and sRGB-encoded, as [`Image::rgba`] gives them), by image and mip
/// level: packed on pages as masks are, without padding (the shader never samples past an image's own texels), and
/// held to a budget the same way.
pub(crate) struct ImageAtlas {
    pub(crate) packer: Packer,
    /// The biggest side it may grow to: a multiple of [`PAGE`], at most the backend's largest texture (see
    /// [`RenderCore::set_image_atlas_budget`]).
    pub(crate) limit: u32,
    /// Each image level's top-left texel (u in the low half, v in the high), by image id and level.
    pub(crate) slots: FastMap<(u64, u32), u32>,
    pub(crate) pending: Vec<ImagePending>,
    /// Whether the build being made may let pages go when it runs out of room: a full build's, which draws every
    /// image it needs (see [`ImageAtlas::evict`]).
    pub(crate) may_evict: bool,
    pub(crate) clears: u64,
}

impl ImageAtlas {
    pub(crate) fn new(limit: u32) -> ImageAtlas {
        ImageAtlas {
            packer: Packer::new(IMAGE_ATLAS_SIZE.min(limit)),
            limit,
            slots: FastMap::default(),
            pending: Vec::new(),
            may_evict: false,
            clears: 0,
        }
    }

    pub(crate) fn size(&self) -> u32 {
        self.packer.size
    }

    /// Starts a full build: a new stamp.
    pub(crate) fn begin(&mut self) {
        self.packer.build = self.packer.build.wrapping_add(1);
    }

    /// Empties it. The images waiting to be copied go too.
    pub(crate) fn clear(&mut self) {
        self.clears += 1;
        self.slots.clear();
        self.pending.clear();
        self.packer.clear();
    }

    /// Empties it at `size` on a side.
    pub(crate) fn resize(&mut self, size: u32) {
        self.packer.resize(size);
        self.clear();
    }

    /// Empties it at twice the size (or its limit, if that's less), when that's bigger. Returns whether it did.
    pub(crate) fn grow(&mut self) -> bool {
        let size = (self.size() * 2).min(self.limit);
        if size <= self.size() {
            return false;
        }
        self.resize(size);
        true
    }

    /// The top-left texel of `image`'s level `level`, put in the first time (and copied by the backend from the
    /// image itself), its page stamped with this build. `Err` when there's no room.
    pub(crate) fn slot(&mut self, image: &Arc<Image>, level: u32) -> Result<u32, ()> {
        let key = (image.id(), level);
        if let Some(&uv) = self.slots.get(&key) {
            self.packer.stamp(uv);
            return Ok(uv);
        }
        let (w, h) = image.level_size(level);
        let (u, v) = self.packer.allocate(w, h, Class::Stable).ok_or(())?;
        let uv = u | v << 16;
        self.slots.insert(key, uv);
        self.pending.push(ImagePending {
            x: u,
            y: v,
            image: image.clone(),
            level,
        });
        Ok(uv)
    }

    /// Makes room, when a full build finds none and it's at its limit: the pages this build hasn't drawn from go,
    /// least recently used first (see [`Packer::evict`]). Below its limit nothing goes: it grows instead. Returns
    /// whether any went; once none can, the rest of the build doesn't ask.
    pub(crate) fn evict(&mut self) -> bool {
        if !self.may_evict || self.packer.evict(self.size() >= self.limit) == 0 {
            self.may_evict = false;
            return false;
        }
        let packer = &self.packer;
        self.slots.retain(|_, uv| !packer.gone_uv(*uv));
        self.pending.retain(|p| !packer.gone_uv(p.x | p.y << 16));
        true
    }

    pub(crate) fn stats(&self) -> AtlasStats {
        AtlasStats {
            size: self.size(),
            limit: self.limit,
            pages: self.packer.pages.len() as u32,
            used_pages: self.packer.used_pages() as u32,
            masks: self.slots.len(),
            evicted_pages: self.packer.evicted_pages,
            clears: self.clears,
        }
    }
}

/// The atlas of glyph and path masks, and beside it the atlas of images.
pub(crate) struct Atlas {
    /// Its pages, and its side, in texels: a multiple of [`PAGE`].
    pub(crate) packer: Packer,
    /// The backend's largest texture.
    pub(crate) max: u32,
    /// The biggest side it may grow to: a multiple of [`PAGE`], at most `max` (see [`RenderCore::set_atlas_budget`]).
    pub(crate) limit: u32,
    /// The masks put in since a backend last copied them: where each goes, and where its pixels start in
    /// `pixels`. Kept from frame to frame for their room.
    pub(crate) pending: Vec<Pending>,
    pub(crate) pixels: Vec<u8>,
    pub(crate) slots: FastMap<GlyphKey, Option<AtlasSlot>>,
    /// The glyphs last looked up, in a slot each by their glyph, subpixel offset and size, ahead of `slots`: a
    /// run of text asks for the same few again and again.
    pub(crate) recent: Box<[Option<Recent>; RECENT]>,
    /// The faces runs have drawn in since their tables were last started again, each with its index in `dense`.
    pub(crate) faces: FastMap<FaceKey, u32>,
    /// The face last looked up in `faces`, and its index: runs side by side are mostly in one.
    pub(crate) last_face: Option<(FaceKey, usize)>,
    /// The faces' slots, looked up ahead of `recent` and `slots`. Kept when the atlas empties, to be filled
    /// again.
    pub(crate) dense: Vec<Pages>,
    /// Vector paths' masks, by [`vector::mask_key`].
    pub(crate) paths: FastMap<MaskKey, Option<AtlasSlot>>,
    /// The paths last looked up, ahead of `paths`, the oldest next to go: copies of an animation or an icon ask
    /// for the same few masks in turn.
    pub(crate) recent_paths: [Option<(MaskKey, Option<AtlasSlot>)>; RECENT_PATHS],
    pub(crate) next_recent_path: usize,
    /// Whether new paths' masks are [`Class::Stable`]: while a full build draws a page, rather than a patch an
    /// animation's next frame (see [`RenderCore::build`]).
    pub(crate) stable_paths: bool,
    /// Whether the build being made may let pages go when it runs out of room: a full build's, which knows every
    /// mask it draws (see [`Build::evict`]).
    pub(crate) may_evict: bool,
    pub(crate) clears: u64,
    /// What rasterizing a path's or a clip's mask works in, kept: an animation asks for new ones every frame.
    pub(crate) mask: MaskScratch,
    /// How many times masks were let go of: a slot found in one epoch is good until the next.
    pub(crate) epoch: u32,
    pub(crate) images: ImageAtlas,
    /// Glyphs' distance fields, by font, glyph and skew: made once, they draw a glyph at any size, from the image
    /// atlas, which copies one in again after letting it go.
    pub(crate) fields: FastMap<(FontId, u32, u32), FieldImage>,
}

impl Atlas {
    pub(crate) fn new(max: u32, limit: u32) -> Atlas {
        Atlas::sized(ATLAS_SIZE.min(limit), max, limit)
    }

    pub(crate) fn sized(size: u32, max: u32, limit: u32) -> Atlas {
        Atlas {
            packer: Packer::new(size),
            max,
            limit,
            pending: Vec::new(),
            pixels: Vec::new(),
            slots: FastMap::default(),
            recent: Box::new([None; RECENT]),
            faces: FastMap::default(),
            last_face: None,
            dense: Vec::new(),
            paths: FastMap::default(),
            recent_paths: [None; RECENT_PATHS],
            next_recent_path: 0,
            stable_paths: true,
            may_evict: false,
            clears: 0,
            mask: MaskScratch::default(),
            epoch: 0,
            images: ImageAtlas::new(atlas_side(IMAGE_ATLAS_BUDGET / 4, max)),
            fields: FastMap::default(),
        }
    }

    /// Its side, in texels.
    pub(crate) fn size(&self) -> u32 {
        self.packer.size
    }

    /// Empties it at `size` on a side, keeping what its maps and lists have room for.
    pub(crate) fn resize(&mut self, size: u32) {
        self.packer.resize(size);
        (self.stable_paths, self.may_evict, self.next_recent_path) = (true, false, 0);
        self.clear();
    }

    /// Empties it at twice the size (or its limit, if that's less), when that's bigger. Returns whether it did.
    pub(crate) fn grow(&mut self) -> bool {
        let size = (self.size() * 2).min(self.limit);
        if size <= self.size() {
            return false;
        }
        self.resize(size);
        true
    }

    /// Starts a full build: a new stamp, and the faces' tables started again when there are too many to keep.
    pub(crate) fn begin(&mut self) {
        self.packer.build = self.packer.build.wrapping_add(1);
        if self.faces.len() > FACES {
            self.faces.clear();
            self.last_face = None;
            self.dense.truncate(FACES);
        }
    }

    /// The [`Class::Stable`] pages that hold masks: past half of them, a build grows the atlas (see
    /// [`RenderCore::build`]).
    pub(crate) fn stable_pages(&self) -> usize {
        self.packer.stable_pages()
    }

    pub(crate) fn stats(&self) -> AtlasStats {
        AtlasStats {
            size: self.size(),
            limit: self.limit,
            pages: self.packer.pages.len() as u32,
            used_pages: self.packer.used_pages() as u32,
            masks: self.slots.values().chain(self.paths.values()).flatten().count(),
            evicted_pages: self.packer.evicted_pages,
            clears: self.clears,
        }
    }

    /// Empties it. The masks waiting to be copied go too: nothing draws them any more.
    pub(crate) fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.clears += 1;
        self.pending.clear();
        self.pixels.clear();
        self.slots.clear();
        self.recent.fill(None);
        self.faces.clear();
        self.last_face = None;
        self.paths.clear();
        self.recent_paths = [None; RECENT_PATHS];
        self.packer.clear();
    }

    /// Places a `w` by `h` mask with a texel of padding, or `None` when there's no room for it (see
    /// [`Packer::allocate`]).
    pub(crate) fn allocate(&mut self, w: u32, h: u32, path: bool) -> Option<(u32, u32)> {
        let class = if path && !self.stable_paths {
            Class::Churn
        } else {
            Class::Stable
        };
        self.packer.allocate(w + 1, h + 1, class)
    }

    /// Makes room, when a full build finds none: the pages holding the masks in `live` (all the build has drawn so
    /// far) are stamped with this build, and of the rest, those the build hasn't touched are let go of, the least
    /// recently stamped first, until a quarter of the pages are free and there's a block for the mask that wanted
    /// one. Below its limit, only [`Class::Churn`] pages go: it grows instead. Returns whether any went: a new
    /// epoch, so what found a slot in one of them looks it up again.
    pub(crate) fn evict(&mut self, live: impl Iterator<Item = u32>) -> bool {
        for uv in live {
            self.packer.stamp(uv);
        }
        if self.packer.evict(self.size() >= self.limit) == 0 {
            return false;
        }
        self.epoch = self.epoch.wrapping_add(1);
        let packer = &self.packer;
        let kept = |slot: &Option<AtlasSlot>| slot.is_none_or(|s| !packer.gone_uv(s.uv));
        self.slots.retain(|_, slot| kept(slot));
        self.paths.retain(|_, slot| kept(slot));
        for r in self.recent.iter_mut() {
            if r.is_some_and(|(_, slot)| !kept(&slot)) {
                *r = None;
            }
        }
        for r in &mut self.recent_paths {
            if r.is_some_and(|(_, slot)| !kept(&slot)) {
                *r = None;
            }
        }
        for page in self.dense.iter_mut().flatten().flatten() {
            for known in page.iter_mut() {
                if known.is_some_and(|slot| !kept(&slot)) {
                    *known = None;
                }
            }
        }
        // Their pixels stay in `pixels` until the next copy, unread.
        self.pending.retain(|p| !packer.gone_uv(p.x | p.y << 16));
        true
    }

    /// The index in `dense` of a run's face, emptying a kept table for one new since the atlas was emptied.
    pub(crate) fn face(&mut self, font: FontId, size: f32, [skew, blur]: [f32; 2]) -> usize {
        let key = (font, size.to_bits(), skew.to_bits(), blur.to_bits());
        if let Some((last, at)) = self.last_face
            && last == key
        {
            return at;
        }
        let next = self.faces.len();
        let at = *self.faces.entry(key).or_insert(next as u32) as usize;
        if at == next {
            match self.dense.get_mut(at) {
                Some(pages) => pages.iter_mut().flatten().for_each(|page| page.fill(None)),
                None => self.dense.push(Vec::new()),
            }
        }
        self.last_face = Some((key, at));
        at
    }

    /// The slot [`Atlas::face_glyph`] gave a glyph in a face before, if it did: small enough to inline where every
    /// glyph of a run is placed, which almost always finds it.
    #[inline]
    pub(crate) fn known_glyph(&self, face: usize, glyph: u32, sub: u8) -> Option<Option<AtlasSlot>> {
        let page = self.dense[face].get(glyph as usize / DENSE)?.as_ref()?;
        page[glyph as usize % DENSE * 4 + usize::from(sub & 3)]
    }

    /// [`Atlas::glyph`] for a run's glyph, in the face [`Atlas::face`] gave.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn face_glyph(
        &mut self,
        face: usize,
        engine: &mut dyn GlyphSource,
        font: FontId,
        glyph: u32,
        size: f32,
        style: [f32; 2],
        sub: u8,
    ) -> Result<Option<AtlasSlot>, ()> {
        let (page, at) = (
            glyph as usize / DENSE,
            glyph as usize % DENSE * 4 + usize::from(sub & 3),
        );
        if page >= PAGES {
            return self.glyph(engine, font, glyph, size, style, sub);
        }
        if let Some(Some(p)) = self.dense[face].get(page)
            && let Some(slot) = p[at]
        {
            return Ok(slot);
        }
        let slot = self.glyph(engine, font, glyph, size, style, sub)?;
        let pages = &mut self.dense[face];
        if pages.len() <= page {
            pages.resize_with(page + 1, || None);
        }
        pages[page].get_or_insert_with(|| Box::new([None; DENSE * 4]))[at] = Some(slot);
        Ok(slot)
    }

    /// The glyph's slot, rasterizing and uploading it the first time. `Err` when the atlas is full.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn glyph(
        &mut self,
        engine: &mut dyn GlyphSource,
        font: FontId,
        glyph: u32,
        size: f32,
        [skew, blur]: [f32; 2],
        sub: u8,
    ) -> Result<Option<AtlasSlot>, ()> {
        let key = (font, glyph, size.to_bits(), sub, skew.to_bits(), blur.to_bits());
        let at = recent_slot(&key);
        if let Some((k, slot)) = self.recent[at]
            && k == key
        {
            return Ok(slot);
        }
        let slot = match self.slots.get(&key) {
            Some(slot) => *slot,
            None => {
                let mask: GlyphMask = blur_mask(glyph_mask(engine, font, glyph, size, skew, sub), blur);
                let slot = self.upload(&mask, false)?;
                self.slots.insert(key, slot);
                slot
            }
        };
        self.recent[at] = Some((key, slot));
        Ok(slot)
    }

    /// The slot of the path's mask whose key ([`vector::mask_key`]'s) is `key`, if it's one of the last few
    /// looked up: small enough to inline where paths are drawn, and an animation draws the same few in turn.
    #[inline]
    pub(crate) fn known_path(&self, key: &MaskKey) -> Option<Option<AtlasSlot>> {
        self.recent_paths
            .iter()
            .flatten()
            .find(|(k, _)| k == key)
            .map(|&(_, slot)| slot)
    }

    /// The slot of a path's mask, its key `key` ([`vector::mask_key`]'s), rasterizing and uploading it the first
    /// time; ask [`Atlas::known_path`] first. `Err` when the atlas is full.
    pub(crate) fn path(
        &mut self,
        key: MaskKey,
        path: &vector::Path,
        t: &vector::Transform,
        style: &vector::PathStyle,
        sub: [u8; 2],
    ) -> Result<Option<AtlasSlot>, ()> {
        let slot = match self.paths.get(&key) {
            Some(&slot) => slot,
            None => {
                let mut scratch = std::mem::take(&mut self.mask);
                let slot = self.upload(path_mask_with(path, t, style, sub, &mut scratch), true);
                self.mask = scratch;
                let slot = slot?;
                self.paths.insert(key, slot);
                slot
            }
        };
        self.recent_paths[self.next_recent_path] = Some((key, slot));
        self.next_recent_path = (self.next_recent_path + 1) % RECENT_PATHS;
        Ok(slot)
    }

    /// The slot of a clip path's mask, as [`Atlas::path`].
    pub(crate) fn clip(&mut self, clip: &ClipPath, sub: [u8; 2]) -> Result<Option<AtlasSlot>, ()> {
        let key = clip_key(clip, sub);
        if let Some(slot) = self.paths.get(&key) {
            return Ok(*slot);
        }
        let mut scratch = std::mem::take(&mut self.mask);
        let slot = self.upload(clip_mask_with(clip, sub, &mut scratch), true);
        self.mask = scratch;
        let slot = slot?;
        self.paths.insert(key, slot);
        Ok(slot)
    }

    /// Where glyph `glyph` of `font`, sheared by `skew`, has its distance field in the image atlas, made the first
    /// time and put in the image atlas when it isn't there: `None` for a glyph without an outline, `Err` when
    /// the image atlas is full.
    pub(crate) fn field(
        &mut self,
        engine: &mut dyn GlyphSource,
        font: FontId,
        glyph: u32,
        skew: f32,
    ) -> Result<Option<FieldSlot>, ()> {
        let f = self.fields.entry((font, glyph, skew.to_bits())).or_insert_with(|| {
            let f = sprig_text::glyph_field(engine, font, glyph, skew);
            let image = Image::from_premultiplied_rgba8(f.w, f.h, f.rgba).ok().map(Arc::new);
            FieldImage { image, x: f.x, y: f.y }
        });
        let Some(image) = &f.image else {
            return Ok(None);
        };
        let uv = self.images.slot(image, 0)?;
        Ok(Some(FieldSlot {
            uv,
            size: image.width() | image.height() << 16,
            x: f.x,
            y: f.y,
        }))
    }

    /// Puts a mask in the atlas: `None` if it covers nothing, `Err` when the atlas is full.
    pub(crate) fn upload(&mut self, mask: &GlyphMask, path: bool) -> Result<Option<AtlasSlot>, ()> {
        if mask.w == 0 || mask.h == 0 || mask.cov.iter().all(|&c| c <= 0.0) {
            return Ok(None);
        }
        let (w, h) = (mask.w as u32, mask.h as u32);
        let (u, v) = self.allocate(w, h, path).ok_or(())?;
        let at = self.pixels.len();
        self.pixels
            .extend(mask.cov.iter().map(|&c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8));
        self.pending.push(Pending { x: u, y: v, w, h, at });
        Ok(Some(AtlasSlot {
            uv: u | v << 16,
            x: mask.x as f32,
            y: mask.y as f32,
            w: w as f32,
            h: h as f32,
        }))
    }
}

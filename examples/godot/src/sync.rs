//! Keeping a render core in step with a document: each update's damage becomes the smallest change to the core
//! that's right (a time step, a patch, a splice, or a whole new build), as [`ScaledList`] works it out.

use sprig::render::RenderCore;
use sprig::{Damage, Document, ListChange, ScaledList};

/// A render core and the display list it was built from, in device pixels.
pub struct Synced {
    pub core: RenderCore,
    list: ScaledList,
}

impl Synced {
    /// A core whose textures may be `max_texture` texels on a side.
    pub fn new(max_texture: u32) -> Synced {
        Synced {
            core: RenderCore::new(max_texture),
            list: ScaledList::new(),
        }
    }

    /// Brings the core up to date with `doc`'s frame, after the update that returned `damage`: every update must
    /// come here once, in order, or the patches go astray. `size` is the root target's in device pixels, and
    /// `scale` the device pixels per CSS pixel the document was laid out at.
    pub fn sync(&mut self, doc: &mut Document, damage: &Damage, scale: f32, size: (u32, u32)) {
        if self.core.view() != Some((size, (0.0, 0.0))) {
            self.core.set_view(size, (0.0, 0.0));
        }
        let Some((frame, engine)) = doc.current_with_engine() else {
            return;
        };
        // A core a budget change emptied is built again whole.
        if !self.core.is_prepared() {
            self.list.forget();
        }
        match self.list.update(&frame.display_list, damage, scale) {
            ListChange::Time(t) => self.core.set_time(t),
            ListChange::Patch(list, ranges) => {
                self.core.patch(list, ranges, engine);
            }
            ListChange::Splice(list, edit) => {
                self.core.splice(list, edit, engine);
            }
            ListChange::Full(list) => self.core.prepare(list, engine),
        }
    }
}

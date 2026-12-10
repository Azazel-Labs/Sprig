//! Keeping a render core in step with a document: each update's damage becomes the smallest change to the core
//! that's right (a time step, a patch, a splice, or a whole new build).

use sprig::render::RenderCore;
use sprig::{Damage, DisplayList, Document};

/// A render core and the display list it was built from, in device pixels.
pub struct Synced {
    pub core: RenderCore,
    /// The display list drawn, scaled to device pixels, kept to patch and splice; `None` before the first build.
    list: Option<DisplayList>,
    scale: f32,
}

impl Synced {
    /// A core whose textures may be `max_texture` texels on a side.
    pub fn new(max_texture: u32) -> Synced {
        Synced {
            core: RenderCore::new(max_texture),
            list: None,
            scale: 0.0,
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
        // A new scale draws everything again, as does a core a budget change emptied.
        let next = self.scale == scale && self.core.is_prepared();
        match (damage, self.list.as_mut().filter(|_| next)) {
            (Damage::None, Some(_)) => self.core.set_time(frame.display_list.time),
            (Damage::Paint(ranges), Some(list)) => {
                list.patch_scaled(&frame.display_list, ranges, scale);
                self.core.patch(list, ranges, engine);
            }
            (Damage::Splice(edit), Some(list)) => {
                list.splice_scaled(&frame.display_list, edit, scale);
                self.core.splice(list, edit, engine);
            }
            _ => {
                let list = frame.display_list.scaled(scale);
                self.core.prepare(&list, engine);
                self.list = Some(list);
            }
        }
        self.scale = scale;
    }
}

//! A front end's copy of the display list at its device scale, brought up to date by each frame's damage.

use std::ops::Range;

use sprig_paint::{DisplayList, Splice};

use crate::Damage;

/// The display list a renderer was given, at the scale it was made at (device pixels to a CSS pixel), kept between
/// frames. [`ScaledList::update`] brings it up to date with a frame's [`Damage`] and says what the renderer is to
/// do with it, which every front end otherwise works out the same way.
#[derive(Debug, Default)]
pub struct ScaledList {
    list: Option<(DisplayList, f32)>,
}

/// What a renderer does with a frame, from [`ScaledList::update`].
#[derive(Debug)]
pub enum ListChange<'a> {
    /// Nothing changed but the clock: set the renderer's time (running transitions move with it).
    Time(f64),
    /// These commands of the list changed in place: patch them.
    Patch(&'a DisplayList, &'a [Range<usize>]),
    /// Commands were taken out and put in: splice them.
    Splice(&'a DisplayList, &'a Splice),
    /// The list is new (or the scale changed, or there was none): prepare it whole.
    Full(&'a DisplayList),
}

impl ScaledList {
    pub fn new() -> ScaledList {
        ScaledList::default()
    }

    /// Brings the list up to date with `frame` (the document's live display list, in CSS pixels) drawn at
    /// `scale`, given what changed since the last update: patched or spliced in place when the scale's the same,
    /// made again otherwise. Give `damage` back to the document after.
    pub fn update<'a>(&'a mut self, frame: &DisplayList, damage: &'a Damage, scale: f32) -> ListChange<'a> {
        let same = self.list.as_ref().is_some_and(|(_, s)| *s == scale);
        if !same || matches!(damage, Damage::Full) {
            return ListChange::Full(&self.list.insert((frame.scaled(scale), scale)).0);
        }
        let (list, _) = self.list.as_mut().expect("a list at this scale");
        match damage {
            Damage::None => ListChange::Time(frame.time),
            Damage::Paint(ranges) => {
                list.patch_scaled(frame, ranges, scale);
                ListChange::Patch(list, ranges)
            }
            Damage::Splice(edit) => {
                list.splice_scaled(frame, edit, scale);
                ListChange::Splice(list, edit)
            }
            Damage::Full => unreachable!("made whole above"),
        }
    }

    /// Lets go of the list: the next update makes it again whole (a new page, or a renderer that forgot).
    pub fn forget(&mut self) {
        self.list = None;
    }

    /// The list as it was last brought up to date, with its scale.
    pub fn get(&self) -> Option<(&DisplayList, f32)> {
        self.list.as_ref().map(|(l, s)| (l, *s))
    }
}

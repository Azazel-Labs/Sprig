//! Tracks and effects: what moves with the clock, written each frame.

use super::*;

impl RenderCore {
    /// Makes the records of `list`'s transitions, counting from its time, and returns their size in bytes: none
    /// without transitions, which nothing then reads.
    pub(crate) fn make_track_records(&mut self, list: &DisplayList) -> usize {
        self.cpu_tracks.clone_from(&list.tracks);
        self.track_base = list.time;
        self.track_time = list.time;
        self.track_records.clear();
        if list.tracks.is_empty() {
            return 0;
        }
        let base = list.time;
        self.track_records.push(TrackRecord::default());
        // An animation's stops follow every track's record.
        let first = 1 + list.tracks.len() as u32;
        let mut stops = std::mem::take(&mut self.track_stops);
        stops.clear();
        self.track_records
            .extend(list.tracks.iter().map(|t| TrackRecord::of(t, base, first, &mut stops)));
        self.track_records.extend_from_slice(&stops);
        self.track_stops = stops;
        size_of_val(self.track_records.as_slice())
    }

    /// Sets the time transitions are drawn at, in seconds on the document's clock ([`DisplayList::time`]): a
    /// write of four bytes, and for a transform that moves, its record and those inside it that aren't relative
    /// (the shader evaluates colors and opacities; transforms are worked out here, once each). A host calls it
    /// each frame a transition runs, when the display list didn't change (prepare and patch take the time from
    /// the list).
    pub fn set_time(&mut self, seconds: f64) {
        self.uploaded = 0;
        self.advance(seconds);
        self.make_effects(seconds, false);
    }

    /// Makes the effects' shapes for `seconds` and queues their write, unless they're made for it already and
    /// not `forced` (by a new build or patch, which may have moved them).
    pub(crate) fn make_effects(&mut self, seconds: f64, forced: bool) {
        if !forced && seconds == self.effects_time {
            return;
        }
        self.effects_time = seconds;
        let had = self.fx.len();
        self.fx.clear();
        for h in &mut self.hosts {
            let Some(e) = &mut h.effect else {
                continue;
            };
            let from = self.fx.len();
            // Its border box in its own units, as the CPU renderer gives it.
            let s = if e.scale > 0.0 { e.scale } else { 1.0 };
            let mut r = h.shape.rect;
            (r.x, r.y, r.w, r.h) = (r.x / s, r.y / s, r.w / s, r.h / s);
            let shape = RRect::new(r, h.shape.radii.map(|v| v / s));
            e.call.paint(&mut self.fx, shape, seconds);
            let alpha = self
                .records
                .get(h.cmd)
                .map_or(1.0, |rec| static_fade(&self.cpu_clips, rec.clip));
            self.fx.fade(from, alpha);
            e.instances = from as u32..self.fx.len() as u32;
        }
        if forced {
            self.write_effect_globals();
        }
        if self.fx.is_empty() && had == 0 {
            return;
        }
        // Room for twice as many, as an effect's frames draw more shapes or fewer.
        let bytes = size_of_val(self.fx.instances());
        self.fit(Buffer::Effects, 2 * bytes);
        self.write(Src::Effects, 0..self.fx.len());
        self.uploaded += bytes as u64;
    }

    /// Writes the uniforms of each effect's draw: its pass's target size and origin, and its scale.
    pub(crate) fn write_effect_globals(&mut self) {
        if !self.hosts.iter().any(|h| h.effect.is_some()) {
            return;
        }
        let stride = GLOBALS_STRIDE as usize;
        let len = self.hosts.len() * stride;
        self.effect_globals.clear();
        self.effect_globals.resize(len, 0);
        for (k, h) in self.hosts.iter().enumerate() {
            let Some(e) = &h.effect else {
                continue;
            };
            let (origin, size) = self.pass_frame(h.pass);
            let s = if e.scale > 0.0 { e.scale } else { 1.0 };
            let g = [size.0 as f32, size.1 as f32, -origin.0, -origin.1, s, 0.0, 0.0, 0.0];
            self.effect_globals[k * stride..k * stride + 32].copy_from_slice(bytemuck::bytes_of(&g));
        }
        self.fit(Buffer::EffectGlobals, len);
        self.write(Src::EffectGlobals, 0..len);
        self.uploaded += len as u64;
    }

    /// Where effect `slot` draws ([`PassItem::Effect`]) in pass `pass`: `None` when none of it shows.
    pub fn effect_place(&self, pass: usize, slot: usize) -> Option<EffectPlace> {
        let h = &self.hosts[slot];
        let e = h.effect.as_ref()?;
        if e.instances.is_empty() {
            return None;
        }
        let (origin, size) = self.pass_frame(pass);
        let to = |x: i32, o: f32, max: u32| ((x as f32 - o).max(0.0) as u32).min(max);
        let [x0, y0, x1, y1] = h.bounds;
        let (sx0, sy0) = (to(x0, origin.0, size.0), to(y0, origin.1, size.1));
        let (sx1, sy1) = (to(x1, origin.0, size.0), to(y1, origin.1, size.1));
        if sx1 <= sx0 || sy1 <= sy0 {
            return None;
        }
        Some(EffectPlace {
            instances: e.instances.clone(),
            globals: slot as u64 * GLOBALS_STRIDE,
            scissor: [sx0, sy0, sx1 - sx0, sy1 - sy0],
        })
    }

    /// [`RenderCore::set_time`], adding what it writes to [`RenderCore::uploaded`].
    pub(crate) fn advance(&mut self, seconds: f64) {
        if seconds == self.track_time || self.cpu_tracks.is_empty() {
            self.track_time = seconds;
            return;
        }
        self.track_time = seconds;
        if !self.motions.is_empty() {
            self.move_transforms(seconds);
        }
        self.time = ((seconds - self.track_base) as f32).to_bits();
        self.uploaded += size_of::<u32>() as u64;
        if !matches!(self.writes.last(), Some(w) if matches!(w.src, Src::Time)) {
            self.writes.push(Write {
                src: Src::Time,
                range: 0..1,
            });
        }
    }
}

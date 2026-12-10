//! Backdrop filters: a copy of what a pass's target holds under the box, filtered in passes of its own. The
//! reference is sprig-wgpu's `backdrop.rs`.

use godot::prelude::*;
use sprig::render::{GLOBALS_STRIDE, PassItem, RenderCore};

use super::{Gpu, pipeline, rect};

impl Gpu {
    /// Does [`PassItem::Backdrop`] `backdrop` of pass `pass`, whose target is `t` (no draw list open on it):
    /// copies what it holds under the box into the copy pass's texture, then draws the filter passes after it,
    /// each into its own texture, for the pass to composite the last one when it goes on.
    pub(super) fn draw_backdrop(
        &mut self,
        core: &RenderCore,
        t: usize,
        pass: usize,
        backdrop: usize,
        set0: Rid,
        no_layer: Rid,
    ) {
        let passes = core.backdrop_passes(backdrop);
        let Some(copy_pass) = passes.start.checked_sub(1) else {
            return;
        };
        let Some(into) = self.pass_target(core, copy_pass) else {
            return;
        };
        let (into, into_size) = (into.texture, into.size);
        let source = self.target(t);
        let (source, size) = (source.texture, source.size);
        let copy = core.backdrop_copy(pass, backdrop);
        let (w, h) = core.passes()[copy_pass].size();
        let [x, y, cw, ch] = copy.as_ref().map_or([0; 4], |c| c.src);
        let (cw, ch) = (cw.min(size.0.saturating_sub(x)), ch.min(size.1.saturating_sub(y)));
        let [dx, dy] = copy.as_ref().map_or([0; 2], |c| c.dst);
        let (cw, ch) = (
            cw.min(into_size.0.saturating_sub(dx)),
            ch.min(into_size.1.saturating_sub(dy)),
        );
        let offset = core.passes()[copy_pass].offset;
        // What the copy doesn't reach (past the target's edge) is clear.
        if dx > offset[0] || dy > offset[1] || dx + cw < offset[0] + w || dy + ch < offset[1] + h {
            self.rd
                .texture_clear(into, Color::from_rgba(0.0, 0.0, 0.0, 0.0), 0, 1, 0, 1);
        }
        if cw > 0 && ch > 0 {
            self.rd.texture_copy(
                source,
                into,
                Vector3::new(x as f32, y as f32, 0.0),
                Vector3::new(dx as f32, dy as f32, 0.0),
                Vector3::new(cw as f32, ch as f32, 1.0),
                0,
                0,
                0,
                0,
            );
        }
        for i in passes {
            let Some(target) = self.pass_target(core, i) else {
                continue;
            };
            let framebuffer = target.framebuffer;
            let p = &core.passes()[i];
            let paint = pipeline(&mut self.rd, &mut self.paint, framebuffer);
            let list = self.begin(framebuffer, true);
            let (w, h) = p.size();
            self.rd.draw_list_bind_render_pipeline(list, paint);
            self.rd.draw_list_bind_uniform_set(list, set0, 0);
            self.rd
                .draw_list_enable_scissor_ex(list)
                .rect(rect(p.offset[0], p.offset[1], w, h))
                .done();
            let globals = i as u64 * GLOBALS_STRIDE;
            for item in &p.items {
                match item {
                    PassItem::Instances(range) => {
                        self.draw_paint(list, no_layer, range.start, range.len() as u32, globals);
                    }
                    PassItem::Layer(child, instance) => {
                        let Some(layer) = self.pass_texture(core, *child) else {
                            continue;
                        };
                        let set = self.layer_set(layer, self.empty);
                        self.draw_paint(list, set, *instance, 1, globals);
                    }
                    // A filter's passes composite the passes before them, and nothing else.
                    _ => {}
                }
            }
            self.rd.draw_list_end();
        }
    }
}

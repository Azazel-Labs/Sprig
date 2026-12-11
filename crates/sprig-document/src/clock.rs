//! The document's clock: animations, transitions and the effects they draw with.

use super::*;

impl Document {
    /// Sets the clock animations play by, in seconds from when they start. The next [`Document::update`]
    /// repaints the ones whose frame moved.
    pub fn set_time(&mut self, seconds: f64) {
        let before = std::mem::replace(&mut self.media.time, seconds);
        // Copies of an animation (a list of spinners) find whether its frame moved once.
        let mut last: Option<(*const Animation, bool, bool)> = None;
        let moved = self.media.playing.iter().filter_map(|(&n, p)| {
            let a = Arc::as_ptr(&p.animation);
            let moved = match last {
                Some((b, looping, moved)) if b == a && looping == p.looping => moved,
                _ => {
                    let moved = p.animation.frame_at(before, p.looping) != p.animation.frame_at(seconds, p.looping);
                    last = Some((a, p.looping, moved));
                    moved
                }
            };
            moved.then_some(n)
        });
        self.svgs_changed.extend(moved);
        // Transitions run in the renderers, from the list's time: nothing is painted again for them, but for a
        // transform with something inside that rewriting it alone can't move (paint doesn't tie it).
        if let Some((frame, _)) = &mut self.current {
            frame.display_list.time = seconds;
            if seconds != before && self.media.tracks.iter().any(|t| t.property == Animatable::Transform) {
                // Marked once, not searched for each track: a page of thousands of turning boxes has as many
                // tracks and painted commands.
                let tied = &mut self.work.tied;
                tied.clear();
                tied.resize(self.media.tracks.len(), false);
                for &(_, k) in &frame.display_list.animated {
                    if let Some(t) = tied.get_mut(k as usize) {
                        *t = true;
                    }
                }
                let pinned = self
                    .media
                    .tracks
                    .iter()
                    .zip(tied.iter())
                    .filter(|(t, tied)| t.property == Animatable::Transform && !**tied);
                self.translated.extend(pinned.map(|(t, _)| t.node));
            }
        }
        self.advance_input(seconds, seconds - before);
    }

    /// The clock's time.
    pub fn time(&self) -> f64 {
        self.media.time
    }

    /// Whether an animation is still playing at the current time: one that loops, or hasn't reached its end, or a
    /// transition that hasn't; or input moves on by itself (a held direction repeating, a fling, a gamepad's
    /// stick scrolling). A host keeps advancing the clock and drawing frames while it is.
    pub fn is_animating(&self) -> bool {
        let time = self.media.time;
        self.media
            .playing
            .values()
            .any(|p| p.looping || time < p.animation.duration())
            || !self.media.tracks.is_empty()
            || !self.media.ramps.is_empty()
            || self.input.moving()
            || self.draws_effects()
    }

    /// Whether the page draws a registered effect, whose frames change with the time.
    pub(crate) fn draws_effects(&self) -> bool {
        !self.media.effects.is_empty()
            && self
                .current
                .as_ref()
                .is_some_and(|(frame, _)| frame.display_list.cmds.iter().any(|c| matches!(c, Cmd::Effect { .. })))
    }

    /// Registers `effect` as `name`, for `effect: <name>` in a page's styles, replacing one registered as that
    /// before. Its parameters are custom properties, `--<name>-<param>`: set in style sheets, inherited, and set
    /// live like any style (an inline style, a class), or overridden by [`Document::set_effect_input`].
    /// Replacing a registration clears its host input overrides. The next update draws the page anew.
    ///
    /// ```
    /// # use sprig_document::Document;
    /// let mut doc = Document::from_html(
    ///     "page",
    ///     r#"<div style="width: 80px; height: 40px; effect: lightning; --lightning-color: gold"></div>"#,
    /// );
    /// doc.register_effect("lightning", sprig_fx::lightning::Lightning::default());
    /// assert!(doc.effects().get("lightning").is_some());
    /// ```
    pub fn register_effect(&mut self, name: &str, effect: impl sprig_fx::effect::Effect) {
        self.forget_effect_inputs(name);
        self.media.effects.register(name, effect);
        self.current = None;
    }

    /// Takes away the effect registered as `name`; returns whether there was one. The next update draws the page
    /// anew, without it.
    pub fn unregister_effect(&mut self, name: &str) -> bool {
        let had = self.media.effects.unregister(name);
        if had {
            self.forget_effect_inputs(name);
            self.current = None;
        }
        had
    }

    /// Registers every effect in `effects` in place of those registered before: a host's set, given to each
    /// document it opens. Changing registries clears host input overrides. The next update draws the page anew.
    pub fn set_effects(&mut self, effects: sprig_fx::effect::Effects) {
        if !sprig_fx::effect::Effects::same(&self.media.effects, &effects) {
            self.media.effects = effects;
            self.media.effect_inputs.clear();
            self.current = None;
        }
    }

    /// The effects registered (see [`Document::register_effect`]).
    pub fn effects(&self) -> &sprig_fx::effect::Effects {
        &self.media.effects
    }

    /// The running transitions, in order of element and property.
    pub fn transitions(&self) -> &[Track] {
        &self.media.tracks
    }
}

impl Document {
    /// Finds again what each `lottie` element plays, for paint and the clock (see [`Media::playing`]).
    pub(crate) fn find_playing(&mut self) {
        let [src, looping] = self.lottie_attrs;
        let playing = &mut self.media.playing;
        playing.clear();
        for &n in &self.lotties {
            let Some(e) = self.tree.element(n) else { continue };
            let Some(animation) = e.attr(src).and_then(|s| self.media.animations.get(s.value.as_str())) else {
                continue;
            };
            playing.insert(
                n,
                Playing {
                    animation: Arc::clone(animation),
                    looping: e.attr(looping).is_some_and(|a| a.value != "false"),
                },
            );
        }
    }

    /// The `lottie` elements.
    pub(crate) fn lotties(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.lotties.iter().copied()
    }

    pub(crate) fn attr(&self, node: NodeId, name: &str) -> Option<&str> {
        let a = self.atoms.get(name)?;
        self.tree.element(node)?.attr(a).map(|a| a.value.as_str())
    }
}

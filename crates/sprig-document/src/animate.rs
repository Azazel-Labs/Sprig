//! Keyframe animations: a track for each property each animation an element's style names animates, started,
//! kept and stopped as styles change, restarted on request, and ended with the clock. The renderers play them
//! (see `sprig_style::animation`), so nothing runs again on the CPU while they do.

use std::sync::Arc;

use sprig_dom::{NodeId, Tree};
use sprig_paint::Media;
use sprig_style::animation::{self, Animation};
use sprig_style::transition::{Animatable, AnimatedValues, Track};
use sprig_style::{ComputedStyle, StyleSheet, Styles};

/// What keeps animations going between updates.
#[derive(Clone, Debug, Default)]
pub(crate) struct Animating {
    /// Animations that played to their end without holding it, so a restyle doesn't start them again: each
    /// element, property and animation name, while the element's style still names it.
    done: Vec<(NodeId, Animatable, Arc<str>)>,
    /// Elements whose animations start again from now at the next update (a caret that moved).
    pub restart: Vec<NodeId>,
}

/// What the tracks are worked out from.
pub(crate) struct Ctx<'a> {
    pub styles: &'a Styles,
    pub sheets: &'a [StyleSheet],
    pub tree: &'a Tree,
    pub viewport: (f32, f32),
}

impl Animating {
    /// Whether there's anything to do with no element restyled.
    pub fn idle(&self, media: &Media) -> bool {
        self.restart.is_empty() && !media.tracks.iter().any(|t| t.animation.is_some())
    }

    /// Forgets elements no longer in the page.
    pub fn retain(&mut self, live: impl Fn(&NodeId) -> bool) {
        self.done.retain(|(n, ..)| live(n));
        self.restart.retain(&live);
    }

    /// Brings the animation tracks in `media` up to date with the styles of `nodes` (restyled, or every element
    /// after a full restyle), the restarts asked for, and the clock, pushing to `repaint` each element whose
    /// drawing that changes. Returns whether any did.
    pub fn sync(
        &mut self,
        media: &mut Media,
        cx: &Ctx<'_>,
        nodes: impl Iterator<Item = NodeId>,
        repaint: &mut Vec<NodeId>,
    ) -> bool {
        let time = media.time;
        let before = repaint.len();
        for node in self.restart.drain(..) {
            for t in media.tracks.iter_mut().filter(|t| t.node == node) {
                if let Some(a) = &mut t.animation {
                    t.start = time + f64::from(a.delay);
                    if let Some(held) = &mut Arc::make_mut(a).held {
                        *held = (time - t.start) as f32;
                    }
                    repaint.push(node);
                }
            }
            self.done.retain(|(n, ..)| *n != node);
        }
        // Over: the style's value is drawn from now on, and the animation isn't started again while it's named.
        let done = &mut self.done;
        media.tracks.retain(|t| {
            let Some(a) = &t.animation else { return true };
            let over = a.held.is_none() && time >= t.end();
            if over {
                done.push((t.node, t.property, a.name.clone()));
                repaint.push(t.node);
            }
            !over
        });
        for node in nodes {
            self.sync_node(media, cx, node, repaint);
        }
        repaint.len() > before
    }

    fn sync_node(&mut self, media: &mut Media, cx: &Ctx<'_>, node: NodeId, repaint: &mut Vec<NodeId>) {
        let time = media.time;
        let style = cx.styles.get(node);
        let named = style.and_then(|s| s.animations.as_ref());
        let has_tracks = media.tracks.iter().any(|t| t.node == node && t.animation.is_some());
        if named.is_none() && !has_tracks && !self.done.iter().any(|(n, ..)| *n == node) {
            return;
        }
        // What the style asks for: each property's track from the last animation that animates it.
        let mut wanted: Vec<Track> = Vec::new();
        if let (Some(style), Some(named)) = (style, named) {
            let parent = cx.tree.node(node).parent().and_then(|p| cx.styles.get(p));
            let initial;
            let parent = match parent {
                Some(p) => p,
                None => {
                    initial = ComputedStyle::default();
                    &initial
                }
            };
            let own = AnimatedValues::of(style);
            for (name, timing) in named.each() {
                let Some(keyframes) = animation::find(cx.sheets, name) else {
                    continue;
                };
                for p in animation::properties(keyframes) {
                    let Some(value) = own.get(p) else { continue };
                    let Some(stops) =
                        animation::stops(keyframes, p, timing.easing, style, parent, cx.styles.root, cx.viewport)
                    else {
                        continue;
                    };
                    let track = Track {
                        node,
                        property: p,
                        from: value,
                        to: value,
                        start: time + f64::from(timing.delay),
                        duration: timing.duration,
                        easing: timing.easing,
                        pivot: [0.0; 4],
                        animation: Some(Arc::new(Animation {
                            name: name.clone(),
                            delay: timing.delay,
                            stops,
                            iterations: timing.iterations,
                            direction: timing.direction,
                            fill: timing.fill,
                            held: timing.paused.then_some(-timing.delay),
                        })),
                    };
                    match wanted.iter_mut().find(|t| t.property == p) {
                        Some(t) => *t = track,
                        None => wanted.push(track),
                    }
                }
            }
        }
        let name_of = |t: &Track| t.animation.as_ref().map(|a| a.name.clone());
        self.done.retain(|(n, p, name)| {
            *n != node
                || wanted
                    .iter()
                    .any(|t| t.property == *p && name_of(t).as_ref() == Some(name))
        });
        for p in Animatable::ALL {
            let k = media.track(node, p);
            let running = k.filter(|&k| media.tracks[k].animation.is_some());
            match (running, wanted.iter().position(|t| t.property == p)) {
                (Some(k), Some(w)) => {
                    let old = &media.tracks[k];
                    let mut new = wanted.swap_remove(w);
                    if name_of(old) == name_of(&new) {
                        // The same animation goes on from where it is, whatever else changed.
                        new.start = old.start;
                        let (was, now) = (
                            old.animation.as_ref().unwrap().held,
                            new.animation.as_ref().unwrap().held,
                        );
                        let a = Arc::make_mut(new.animation.as_mut().unwrap());
                        match (was, now.is_some()) {
                            // Paused: held where it is.
                            (None, true) => a.held = Some((time - old.start) as f32),
                            // Played again: from where it was held.
                            (Some(e), false) => new.start = time - f64::from(e),
                            (held, _) => a.held = held,
                        }
                    }
                    if media.tracks[k] != new {
                        media.tracks[k] = new;
                        repaint.push(node);
                    }
                }
                (Some(k), None) => {
                    media.tracks.remove(k);
                    repaint.push(node);
                }
                (None, Some(w)) => {
                    let new = wanted.swap_remove(w);
                    let name = name_of(&new).expect("an animation's track");
                    if self.done.iter().any(|(n, q, d)| *n == node && *q == p && *d == name) {
                        continue;
                    }
                    // Over a transition of the property, if one runs.
                    match k {
                        Some(k) => media.tracks[k] = new,
                        None => {
                            let at = media.tracks.partition_point(|t| (t.node, t.property) < (node, p));
                            media.tracks.insert(at, new);
                        }
                    }
                    repaint.push(node);
                }
                (None, None) => {}
            }
        }
    }
}

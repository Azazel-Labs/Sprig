//! Keyframe animations: a track for each property each animation an element's style names animates, started,
//! kept and stopped as styles change, restarted on request, and ended with the clock. The renderers play them
//! (see `sprig_style::animation`), so nothing runs again on the CPU while they do.

use std::sync::Arc;

use sprig_dom::{NodeId, Tree};
use sprig_layout::LayoutResult;
use sprig_paint::Media;
use sprig_style::animation::{self, Animation};
use sprig_style::transition::{Animatable, AnimatedValue, AnimatedValues, Ops, Track};
use sprig_style::{ComputedStyle, StyleSheet, Styles};

use crate::{AnimationEvent, AnimationEventKind};

/// What keeps animations going between updates.
#[derive(Clone, Debug, Default)]
pub(crate) struct Animating {
    /// Animations that played to their end without holding it, so a restyle doesn't start them again: each
    /// element, property and animation name, while the element's style still names it.
    done: Vec<(NodeId, Animatable, Arc<str>)>,
    /// Elements whose animations start again from now at the next update (a caret that moved).
    pub restart: Vec<NodeId>,
    /// Whether to report where animations get to, in `events` (while the event log is on).
    reporting: bool,
    /// Where each animation reported was last, in order of element and name.
    reported: Vec<Reported>,
    pub events: Vec<AnimationEvent>,
}

/// How far an animation's events have been reported.
#[derive(Clone, Debug)]
struct Reported {
    node: NodeId,
    name: Arc<str>,
    phase: Phase,
    /// Seconds of it played as of the last sync, for a cancel.
    elapsed: f64,
    /// Whether this sync found its track.
    found: bool,
}

/// Where an animation is in its run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    /// In its delay.
    Waiting,
    /// In its iteration counted from 0.
    Playing(u64),
    Ended,
}

/// Where the animation `t` plays is at `time`, and how many seconds of it have played (0 in its delay, its length
/// once it's over).
fn phase(t: &Track, a: &Animation, time: f64) -> (Phase, f64) {
    let elapsed = a.held.map_or(time - t.start, f64::from);
    // An iteration of no time makes a run of no time, however many iterations.
    let length = if t.duration > 0.0 { a.length(t.duration) } else { 0.0 };
    if elapsed < 0.0 {
        (Phase::Waiting, 0.0)
    } else if elapsed >= length {
        (Phase::Ended, length)
    } else {
        (Phase::Playing((elapsed / f64::from(t.duration)) as u64), elapsed)
    }
}

/// Whether an animation is the user agent's own (the caret's blink), which reports nothing: its keyframes are
/// named `sprig-`.
fn user_agents(a: &Animation) -> bool {
    a.name.starts_with("sprig-")
}

/// What the tracks are worked out from.
pub(crate) struct Ctx<'a> {
    pub styles: &'a Styles,
    pub sheets: &'a [StyleSheet],
    pub tree: &'a Tree,
    pub viewport: (f32, f32),
    /// The boxes a transform's percentages are of.
    pub layout: &'a LayoutResult,
}

impl Ctx<'_> {
    /// `node`'s border box size, or nothing for one not laid out yet.
    fn size(&self, node: NodeId) -> (f32, f32) {
        self.layout.box_index(node).map_or((0.0, 0.0), |i| {
            (self.layout.boxes[i].rect.w, self.layout.boxes[i].rect.h)
        })
    }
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
        self.reported.retain(|r| live(&r.node));
    }

    /// Starts or stops reporting where animations get to, for the event log. Those playing in `media` as it
    /// starts are taken as they are, reporting nothing of where they got to before.
    pub fn report(&mut self, on: bool, media: &Media) {
        if on && !self.reporting {
            for t in &media.tracks {
                let Some(a) = t.animation.as_ref().filter(|a| !user_agents(a)) else {
                    continue;
                };
                if let Err(at) = self.find(t.node, &a.name) {
                    let (phase, elapsed) = phase(t, a, media.time);
                    self.reported.insert(
                        at,
                        Reported {
                            node: t.node,
                            name: a.name.clone(),
                            phase,
                            elapsed,
                            found: true,
                        },
                    );
                }
            }
        }
        if !on {
            self.reported.clear();
            self.events.clear();
        }
        self.reporting = on;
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
        let mut over_now = Vec::new();
        media.tracks.retain(|t| {
            let Some(a) = &t.animation else { return true };
            let over = a.held.is_none() && time >= t.end();
            if over {
                done.push((t.node, t.property, a.name.clone()));
                repaint.push(t.node);
                if self.reporting && !user_agents(a) {
                    over_now.push((t.node, a.name.clone(), phase(t, a, time).1));
                }
            }
            !over
        });
        for node in nodes {
            self.sync_node(media, cx, node, repaint);
        }
        if self.reporting {
            self.report_events(media, time, &over_now);
        }
        repaint.len() > before
    }

    /// Works out again the transform animations whose keyframes are of their element's size (percentages), for
    /// the boxes laid out since, pushing to `repaint` each element whose drawing that changes.
    pub fn resize(&mut self, media: &mut Media, cx: &Ctx<'_>, repaint: &mut Vec<NodeId>) {
        let mut stale = Vec::new();
        for t in &media.tracks {
            if let Some(size) = t.animation.as_ref().and_then(|a| a.size)
                && size != cx.size(t.node)
                && stale.last() != Some(&t.node)
            {
                stale.push(t.node);
            }
        }
        for node in stale {
            self.sync_node(media, cx, node, repaint);
        }
    }

    /// Where animation `name` of `node` is in [`Animating::reported`], or where it would go.
    fn find(&self, node: NodeId, name: &str) -> Result<usize, usize> {
        self.reported
            .binary_search_by(|r| (r.node, &*r.name).cmp(&(node, name)))
    }

    /// [`Animating::find`] for a report at `lo` or after, where those of `node` start if it has any.
    fn find_from(&self, lo: usize, node: NodeId, name: &str) -> Result<usize, usize> {
        let mut i = lo;
        while let Some(r) = self.reported.get(i).filter(|r| r.node == node) {
            match (*r.name).cmp(name) {
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Equal => return Ok(i),
                std::cmp::Ordering::Greater => break,
            }
        }
        Err(i)
    }

    /// Reports where each animation got to since the last sync: the animations of `media`'s tracks, and those that
    /// played to their end at `time` and were let go of, `over`, with their lengths.
    fn report_events(&mut self, media: &Media, time: f64, over: &[(NodeId, Arc<str>, f64)]) {
        let push = |events: &mut Vec<AnimationEvent>, r: &Reported, kind, elapsed: f64| {
            events.push(AnimationEvent {
                node: r.node,
                name: r.name.clone(),
                kind,
                elapsed: elapsed as f32,
            })
        };
        for r in &mut self.reported {
            r.found = false;
        }
        // The tracks are in order of element, as the reports are: those of elements before this track's are
        // passed once, not searched for each track (a page of thousands of animations has as many reports).
        let mut lo = 0;
        // Each animation once, however many properties it animates: its tracks are together, by element.
        for (k, t) in media.tracks.iter().enumerate() {
            let Some(a) = t.animation.as_ref().filter(|a| !user_agents(a)) else {
                continue;
            };
            let earlier = &media.tracks[..k];
            let same = |u: &Track| u.node == t.node && u.animation.as_ref().is_some_and(|b| b.name == a.name);
            if earlier.iter().rev().take_while(|u| u.node == t.node).any(same) {
                continue;
            }
            let (now, elapsed) = phase(t, a, time);
            while self.reported.get(lo).is_some_and(|r| r.node < t.node) {
                lo += 1;
            }
            let found = self.find_from(lo, t.node, &a.name);
            debug_assert_eq!(found, self.find(t.node, &a.name), "the reports are in order");
            let at = match found {
                Ok(i) => i,
                Err(at) => {
                    // New this sync: started already if its delay was none, or negative.
                    let r = Reported {
                        node: t.node,
                        name: a.name.clone(),
                        phase: now,
                        elapsed,
                        found: true,
                    };
                    if now != Phase::Waiting {
                        let start = f64::from(-a.delay).clamp(0.0, elapsed);
                        push(&mut self.events, &r, AnimationEventKind::Start, start);
                    }
                    if now == Phase::Ended {
                        push(&mut self.events, &r, AnimationEventKind::End, elapsed);
                    }
                    self.reported.insert(at, r);
                    continue;
                }
            };
            let r = &mut self.reported[at];
            r.found = true;
            r.elapsed = elapsed;
            let was = std::mem::replace(&mut r.phase, now);
            let r = &self.reported[at];
            match (was, now) {
                // Restarted, or nothing passed.
                _ if now <= was => {}
                (Phase::Waiting, _) => {
                    push(&mut self.events, r, AnimationEventKind::Start, 0.0);
                    if now == Phase::Ended {
                        push(&mut self.events, r, AnimationEventKind::End, elapsed);
                    }
                }
                (Phase::Playing(_), Phase::Playing(n)) => {
                    push(
                        &mut self.events,
                        r,
                        AnimationEventKind::Iteration,
                        n as f64 * f64::from(t.duration),
                    );
                }
                (Phase::Playing(_), _) => push(&mut self.events, r, AnimationEventKind::End, elapsed),
                (Phase::Ended, _) => {}
            }
        }
        // Played to their end and let go of this sync: each once, however many properties it animated.
        for (k, (node, name, length)) in over.iter().enumerate() {
            if over[..k].iter().any(|(n, m, _)| n == node && m == name) {
                continue;
            }
            let r = match self.find(*node, name) {
                Ok(i) if self.reported[i].found => continue,
                Ok(i) => self.reported.remove(i),
                Err(_) => Reported {
                    node: *node,
                    name: name.clone(),
                    phase: Phase::Waiting,
                    elapsed: 0.0,
                    found: false,
                },
            };
            if r.phase == Phase::Waiting {
                push(&mut self.events, &r, AnimationEventKind::Start, 0.0);
            }
            if r.phase != Phase::Ended {
                push(&mut self.events, &r, AnimationEventKind::End, *length);
            }
        }
        // Gone before their end.
        let events = &mut self.events;
        self.reported.retain(|r| {
            if !r.found && r.phase != Phase::Ended {
                push(events, r, AnimationEventKind::Cancel, r.elapsed);
            }
            r.found
        });
    }

    fn sync_node(&mut self, media: &mut Media, cx: &Ctx<'_>, node: NodeId, repaint: &mut Vec<NodeId>) {
        let time = media.time;
        let style = cx.styles.get(node);
        let named = style.and_then(|s| s.animations.as_ref());
        let first = media.tracks.partition_point(|t| t.node < node);
        let has_tracks = media.tracks[first..]
            .iter()
            .take_while(|t| t.node == node)
            .any(|t| t.animation.is_some());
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
            let size = cx.size(node);
            for (name, timing) in named.each() {
                let Some(keyframes) = animation::find(cx.sheets, name) else {
                    continue;
                };
                for p in animation::properties(keyframes) {
                    let value = own.get(p).unwrap_or_else(|| {
                        let ctx = style.length_ctx(cx.styles.root, cx.viewport);
                        AnimatedValue::Transform(Ops::of(&own.transform, size, &ctx).value())
                    });
                    let root = cx.styles.root;
                    let Some((stops, relative)) =
                        animation::stops(keyframes, p, timing.easing, style, parent, root, cx.viewport, size)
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
                        scale: 1.0,
                        animation: Some(Arc::new(Animation {
                            name: name.clone(),
                            delay: timing.delay,
                            stops,
                            iterations: timing.iterations,
                            direction: timing.direction,
                            fill: timing.fill,
                            held: timing.paused.then_some(-timing.delay),
                            size: relative.then_some(size),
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

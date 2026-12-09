//! Starting transitions from a restyle, and the moves and inputs they animate.

use super::*;

/// Adds to `nodes` the boxes whose geometry changed from `old` to `new`, and to `texts` the texts whose layout
/// did, when the two have the same shape: the same boxes and texts in the same order, styled by the same
/// elements, so a display list built from `old` can be patched. Returns `false` when the shape changed, or when
/// so much moved that building the list again is cheaper.
pub(crate) fn layout_moves(
    old: &LayoutResult,
    new: &LayoutResult,
    paint: &PaintIndex,
    nodes: &mut Vec<NodeId>,
    texts: &mut Vec<usize>,
) -> bool {
    if old.root() != new.root() || old.boxes.len() != new.boxes.len() || old.texts.len() != new.texts.len() {
        return false;
    }
    let budget = (new.boxes.len() + new.texts.len()) / 2;
    let mut moved = 0;
    for (i, (a, b)) in old.boxes.iter().zip(&new.boxes).enumerate() {
        if a.node != b.node || old.children(a) != new.children(b) {
            return false;
        }
        // Drawn in a group that moved with it, a box that moved is drawn the same.
        if paint.box_moved(old, new, i) {
            nodes.push(b.node);
            moved += 1;
        }
    }
    for (i, (a, b)) in old.texts.iter().zip(&new.texts).enumerate() {
        if a.owner != b.owner {
            return false;
        }
        let same_content = sprig_layout::Held::ptr_eq(&a.content, &b.content);
        // Another content, styled by the same nodes; one lent on to another text isn't known.
        if !same_content && !a.content.get().is_some_and(|x| sprig_layout::same_nodes(x, &b.content)) {
            return false;
        }
        if !same_content || paint.text_moved(old, new, i) {
            texts.push(i);
            moved += 1;
        }
    }
    moved <= budget
}

/// Starts, turns and stops transitions after a restyle (`from`, each changed element's animatable values before
/// it, taken), and ends those whose time is up, pushing to `repaint` the elements whose drawing that changes.
/// `restyled` says whether styles changed, so tracks are checked against them. A transform's lengths are resolved
/// against the box `layout` has for its element (the one drawn until now). Returns whether any did.
pub(crate) fn transition(
    media: &mut Media,
    styles: &Styles,
    layout: &LayoutResult,
    viewport: (f32, f32),
    from: &mut Vec<(NodeId, AnimatedValues)>,
    restyled: bool,
    repaint: &mut Vec<NodeId>,
) -> bool {
    let time = media.time;
    let before = repaint.len();
    let size = |node: NodeId| {
        layout
            .box_index(node)
            .map_or((0.0, 0.0), |i| (layout.boxes[i].rect.w, layout.boxes[i].rect.h))
    };
    for (node, was) in from.drain(..) {
        let Some(style) = styles.get(node) else { continue };
        ramp_inputs(
            media,
            style,
            node,
            &was,
            &style.length_ctx(styles.root, viewport),
            repaint,
        );
        let now = AnimatedValues::of(style);
        for p in Animatable::ALL {
            let running = media.track(node, p);
            // A keyframe animation of the property is drawn over any transition of it.
            if running.is_some_and(|k| media.tracks[k].animation.is_some()) {
                continue;
            }
            let old = running.map(|k| &media.tracks[k]);
            // The ends, from where it is (a running transition's value now, or the value before), and whether a
            // running one is going back to where it started.
            let ends = match (was.get(p), now.get(p)) {
                (Some(a), Some(b)) => {
                    if a == b {
                        continue;
                    }
                    let start = old.map_or(a, |t| t.at(time));
                    (start != b).then(|| (start, b, old.is_some_and(|t| t.from == b)))
                }
                _ => {
                    if was.transform == now.transform {
                        continue;
                    }
                    let ctx = style.length_ctx(styles.root, viewport);
                    let to = Ops::of(&now.transform, size(node), &ctx);
                    let start = match old.map(|t| t.at(time)) {
                        Some(AnimatedValue::Transform(v)) => Ops::from_value(&v),
                        _ => Ops::of(&was.transform, size(node), &ctx),
                    };
                    let (a, b) = transform_pair(&start, &to);
                    let back = old.is_some_and(
                        |t| matches!(t.from, AnimatedValue::Transform(f) if same_matrix(&f.matrix(), &to.matrix())),
                    );
                    (a != b).then_some((AnimatedValue::Transform(a), AnimatedValue::Transform(b), back))
                }
            };
            let timing = style.transitions.as_ref().and_then(|t| t.of(p));
            let track = timing.zip(ends).map(|(tm, (start, to, back))| {
                // Going back to where a running transition started takes as long as it took to get here (CSS's
                // reversing shortening).
                let factor = match old {
                    Some(t) if back && time >= t.start => t.progress(time).clamp(0.0, 1.0),
                    _ => 1.0,
                };
                let delay = if tm.delay < 0.0 { tm.delay * factor } else { tm.delay };
                Track {
                    node,
                    property: p,
                    from: start,
                    to,
                    start: time + f64::from(delay),
                    duration: tm.duration * factor,
                    easing: tm.easing,
                    pivot: [0.0; 4],
                    scale: 1.0,
                    animation: None,
                }
            });
            match (running, track) {
                (Some(k), Some(t)) => media.tracks[k] = t,
                (None, Some(t)) => {
                    let at = media.tracks.partition_point(|x| (x.node, x.property) < (node, p));
                    media.tracks.insert(at, t);
                }
                (Some(k), None) => {
                    media.tracks.remove(k);
                }
                (None, None) => continue,
            }
            repaint.push(node);
        }
    }
    // Over, or no longer what the element's style says (its style changed without a transition of it, it no
    // longer transitions the property, or it's no longer drawn): the style's value is drawn from now on.
    // Keyframe animations are kept up to date by `animate::sync`.
    media.tracks.retain(|t| {
        let stays = t.animation.is_some()
            || time < t.end()
                && (!restyled
                    || styles.get(t.node).is_some_and(|s| {
                        let target = match AnimatedValues::of(s).get(t.property) {
                            Some(v) => v == t.to,
                            None => match t.to {
                                AnimatedValue::Transform(to) => {
                                    let ctx = s.length_ctx(styles.root, viewport);
                                    same_matrix(&Ops::of(&s.transform, size(t.node), &ctx).matrix(), &to.matrix())
                                }
                                _ => false,
                            },
                        };
                        target && s.transitions.as_ref().is_some_and(|tr| tr.of(t.property).is_some())
                    }));
        if !stays {
            repaint.push(t.node);
        }
        stays
    });
    // The same of effects' inputs.
    let effects = media.effects.clone();
    media.ramps.retain(|r| {
        let stays = time < r.ramp.end()
            && (!restyled
                || styles.get(r.node).is_some_and(|s| {
                    let ctx = s.length_ctx(styles.root, viewport);
                    input_target(&effects, s, &r.property, &ctx) == Some(r.to)
                        && s.transitions
                            .as_ref()
                            .is_some_and(|tr| tr.of_custom(&r.property).is_some())
                }));
        if !stays {
            repaint.push(r.node);
        }
        stays
    });
    repaint.len() > before
}

/// Starts, turns and stops transitions of the inputs of `node`'s effects after a restyle: those whose custom
/// properties changed from `was` to what `style` has now, read as their params' kinds (lengths with `ctx`).
pub(crate) fn ramp_inputs(
    media: &mut Media,
    style: &ComputedStyle,
    node: NodeId,
    was: &AnimatedValues,
    ctx: &sprig_style::values::LengthCtx,
    repaint: &mut Vec<NodeId>,
) {
    if Arc::ptr_eq(&was.custom, &style.custom) || media.effects.is_empty() {
        return;
    }
    let Some(names) = &style.effect else { return };
    let effects = media.effects.clone();
    let time = media.time;
    for name in names.iter() {
        let Some(e) = effects.get(name) else { continue };
        for (i, param) in e.params().iter().enumerate() {
            let property = e.property(i);
            let before = was
                .custom
                .iter()
                .rev()
                .find(|(n, _)| &**n == property)
                .map(|(_, v)| &**v);
            let after = style.custom_property(property);
            if before == after {
                continue;
            }
            let value = |text: Option<&str>| {
                text.and_then(|t| param.parse(t, ctx, style.color))
                    .unwrap_or(param.default)
            };
            let to = value(after);
            let running = media.ramp(node, property);
            let old = running.map(|k| &media.ramps[k]);
            // From where it is: a running transition's value now, or the value before.
            let start = old.map_or_else(|| value(before), |r| r.ramp.at(r.to, time));
            let timing = style.transitions.as_ref().and_then(|t| t.of_custom(property));
            let ramp = timing.filter(|_| start != to).map(|tm| {
                // Going back to where a running transition started takes as long as it took to get here.
                let factor = match old {
                    Some(r) if r.ramp.from == to && time >= r.ramp.start => r.ramp.progress(time).clamp(0.0, 1.0),
                    _ => 1.0,
                };
                let delay = if tm.delay < 0.0 { tm.delay * factor } else { tm.delay };
                ParamRamp {
                    node,
                    property: Arc::from(property),
                    to,
                    ramp: sprig_fx::effect::Ramp {
                        from: start,
                        start: time + f64::from(delay),
                        duration: tm.duration * factor,
                        easing: tm.easing,
                    },
                }
            });
            match (running, ramp) {
                (Some(k), Some(r)) => media.ramps[k] = r,
                (None, Some(r)) => {
                    let at = media
                        .ramps
                        .partition_point(|x| (x.node, &*x.property) < (node, property));
                    media.ramps.insert(at, r);
                }
                (Some(k), None) => {
                    media.ramps.remove(k);
                }
                (None, None) => continue,
            }
            repaint.push(node);
        }
    }
}

/// The value custom property `property` gives the input of one of `style`'s effects that reads it, or that
/// input's default where it's unset: `None` if none of its effects reads it.
pub(crate) fn input_target(
    effects: &sprig_fx::effect::Effects,
    style: &ComputedStyle,
    property: &str,
    ctx: &sprig_style::values::LengthCtx,
) -> Option<sprig_fx::effect::Value> {
    let names = style.effect.as_ref()?;
    names.iter().filter_map(|n| effects.get(n)).find_map(|e| {
        let i = (0..e.params().len()).find(|&i| e.property(i) == property)?;
        let param = &e.params()[i];
        Some(
            style
                .custom_property(property)
                .and_then(|t| param.parse(t, ctx, style.color))
                .unwrap_or(param.default),
        )
    })
}

/// Whether two transforms are the same but for rounding.
pub(crate) fn same_matrix(a: &[f32; 6], b: &[f32; 6]) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (x - y).abs() <= 1e-4 * x.abs().max(y.abs()).max(1.0))
}

// A document runs on a thread of its own (a window's page thread): whatever it holds has to let it move there.
const _: () = {
    const fn send<T: Send>() {}
    send::<Document>();
};

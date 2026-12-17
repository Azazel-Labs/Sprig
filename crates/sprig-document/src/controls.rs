//! Checkboxes, radio buttons and sliders: `<input type="checkbox">`, `type="radio"` and `type="range"`.
//!
//! Each holds anonymous boxes the user-agent stylesheet draws, and a page restyles like any other element. A
//! checkbox or radio button holds a `sprig-check` mark, shown while it's checked (`:checked`). A slider holds
//! a `sprig-track` with a `sprig-fill` and a `sprig-thumb` in it, and the fill's width is the value's place
//! between `min` and `max`, so the thumb at the fill's end follows it.
//!
//! A click, Space or a gamepad's press toggles a checkbox and checks a radio button, which unchecks the others
//! of its group: the radio buttons with its `name` in the same `form` (or outside any). The arrow keys move the
//! check through a group, and a `<label>` activates the control it names (`for`) or holds. A slider moves with
//! the pointer pressed or dragged on it, the arrow keys by its `step`, Page Up and Down by a tenth of its range,
//! and Home and End to its ends. Each change is a [`KeyOutcome::Edited`].

use sprig_dom::{ElementState, NodeId};

use crate::Document;
use crate::focus::{Key, KeyOutcome};

/// The `type`s of an `input` that are controls rather than text fields.
pub(crate) const CONTROL_TYPES: &[&str] = &["checkbox", "radio", "range"];

/// What kind of control an `input` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Check,
    Radio,
    Range,
}

impl Kind {
    /// The control an `input` with `type` is, if it's one.
    pub(crate) fn of(type_name: Option<&str>) -> Option<Kind> {
        let t = type_name?.trim();
        [Kind::Check, Kind::Radio, Kind::Range]
            .into_iter()
            .zip(CONTROL_TYPES)
            .find(|(_, n)| t.eq_ignore_ascii_case(n))
            .map(|(k, _)| k)
    }
}

/// A slider's bounds and value, as HTML reads them from `min`, `max`, `step` and `value`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    min: f64,
    max: f64,
    /// 0 for `step="any"`.
    step: f64,
    value: f64,
}

impl Span {
    /// The bounds from the attributes: `min` 0, `max` 100 (and never below `min`), `step` 1.
    fn read(min: Option<&str>, max: Option<&str>, step: Option<&str>) -> Span {
        let num = |v: Option<&str>| v.and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite());
        let min = num(min).unwrap_or(0.0);
        let max = num(max).unwrap_or(100.0).max(min);
        let step = match step {
            Some(s) if s.trim().eq_ignore_ascii_case("any") => 0.0,
            s => num(s).filter(|&s| s > 0.0).unwrap_or(1.0),
        };
        let mut span = Span {
            min,
            max,
            step,
            value: 0.0,
        };
        span.value = span.fit(min + (max - min) / 2.0);
        span
    }

    /// `v` in the bounds and on a step from `min`: the nearest step, or the last one before `max`.
    fn fit(&self, v: f64) -> f64 {
        let v = if v.is_finite() {
            v.clamp(self.min, self.max)
        } else {
            self.min
        };
        if self.step == 0.0 {
            return v;
        }
        let steps = ((v - self.min) / self.step).round();
        let last = ((self.max - self.min) / self.step).floor();
        // Rounded to what the step's decimals can say, so 0.1 steps read 0.3, not 0.30000000000000004.
        let snapped = self.min + steps.min(last) * self.step;
        (snapped * 1e9).round() / 1e9
    }

    /// Where the value is from `min` to `max`, from 0 to 1.
    fn share(&self) -> f64 {
        if self.max > self.min {
            (self.value - self.min) / (self.max - self.min)
        } else {
            0.0
        }
    }
}

/// A control and its anonymous boxes.
#[derive(Debug)]
struct Control {
    node: NodeId,
    kind: Kind,
    checked: bool,
    span: Span,
    /// Its value as text: a slider's number; a checkbox's or radio button's `value` attribute, or `on`.
    text: String,
    /// A checkbox's or radio button's `sprig-check`; a slider's `sprig-track`.
    part: NodeId,
    /// A slider's `sprig-fill`.
    fill: Option<NodeId>,
}

/// The document's controls.
#[derive(Debug, Default)]
pub(crate) struct Controls {
    list: Vec<Control>,
}

impl Document {
    /// Makes `input` element `node` a control of `kind`: gives it its anonymous boxes and reads its attributes.
    /// The caller has emptied it, and records what's added and marks the tree restructured.
    pub(crate) fn make_control(&mut self, node: NodeId, kind: Kind) {
        let (part, fill) = match kind {
            Kind::Check | Kind::Radio => (self.new_element(node, "sprig-check", &[]), None),
            Kind::Range => {
                let track = self.new_element(node, "sprig-track", &[]);
                let fill = self.new_element(track, "sprig-fill", &[]);
                self.new_element(track, "sprig-thumb", &[]);
                (track, Some(fill))
            }
        };
        self.controls.list.push(Control {
            node,
            kind,
            checked: false,
            span: Span::read(None, None, None),
            text: String::new(),
            part,
            fill,
        });
        let i = self.controls.list.len() - 1;
        self.read_bounds(i);
        let checked = self.attr(node, "checked").is_some();
        let value = self.attr(node, "value").map(str::to_owned);
        match kind {
            Kind::Range => {
                if let Some(v) = value {
                    self.set_control_value(i, &v);
                }
            }
            Kind::Check | Kind::Radio => {
                self.controls.list[i].text = value.unwrap_or_else(|| "on".into());
                self.set_control_checked(i, checked);
            }
        }
        self.show_control(i);
    }

    /// Lets go of the controls whose nodes were removed from the tree.
    pub(crate) fn forget_controls(&mut self) {
        let tree = &self.tree;
        self.controls
            .list
            .retain(|c| tree.get(c.node).is_some() && tree.get(c.part).is_some());
    }

    /// Lets go of control `node` (its anonymous boxes are the caller's to remove).
    pub(crate) fn drop_control(&mut self, node: NodeId) {
        self.controls.list.retain(|c| c.node != node);
    }

    fn control_index(&self, node: NodeId) -> Option<usize> {
        self.controls.list.iter().position(|c| c.node == node)
    }

    /// What kind of control `node` is, if it's one.
    pub(crate) fn control_kind(&self, node: NodeId) -> Option<Kind> {
        self.controls.list.iter().find(|c| c.node == node).map(|c| c.kind)
    }

    /// Re-reads control `i`'s `min`, `max` and `step`, keeping its value in them.
    fn read_bounds(&mut self, i: usize) {
        let node = self.controls.list[i].node;
        let span = Span::read(self.attr(node, "min"), self.attr(node, "max"), self.attr(node, "step"));
        let c = &mut self.controls.list[i];
        if c.kind != Kind::Range {
            return;
        }
        let had = if c.text.is_empty() { span.value } else { c.span.value };
        c.span = Span {
            value: span.fit(had),
            ..span
        };
        c.text = format_number(c.span.value);
    }

    /// Sets control `i`'s value from text: a slider's number, fitted to its bounds and step (an unreadable one
    /// is its default). A checkbox's or radio button's `value` is only text. Returns whether it changed.
    fn set_control_value(&mut self, i: usize, value: &str) -> bool {
        let c = &mut self.controls.list[i];
        if c.kind != Kind::Range {
            if c.text == value {
                return false;
            }
            c.text = value.to_owned();
            return true;
        }
        let span = c.span;
        let v = value.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let v = v.unwrap_or(span.min + (span.max - span.min) / 2.0);
        self.set_range(i, span.fit(v))
    }

    /// Moves slider `i` to `v`, already fitted. Returns whether it moved.
    fn set_range(&mut self, i: usize, v: f64) -> bool {
        let c = &mut self.controls.list[i];
        if c.span.value == v && !c.text.is_empty() {
            return false;
        }
        c.span.value = v;
        c.text = format_number(v);
        self.show_control(i);
        true
    }

    /// Checks or unchecks control `i` (`:checked`); a radio button checked unchecks the rest of its group.
    /// Returns whether it changed.
    fn set_control_checked(&mut self, i: usize, on: bool) -> bool {
        let c = &self.controls.list[i];
        if c.kind == Kind::Range {
            return false;
        }
        let (node, kind) = (c.node, c.kind);
        if on && kind == Kind::Radio {
            for j in self.group_of(node) {
                if j != i && self.controls.list[j].checked {
                    self.controls.list[j].checked = false;
                    self.show_control(j);
                }
            }
        }
        if self.controls.list[i].checked == on {
            return false;
        }
        self.controls.list[i].checked = on;
        self.show_control(i);
        true
    }

    /// Shows control `i`'s state: `:checked`, or a slider's fill as wide as its value's place.
    fn show_control(&mut self, i: usize) {
        let c = &self.controls.list[i];
        let (node, checked, fill) = (c.node, c.checked, c.fill);
        let share = c.span.share();
        self.set_state(node, ElementState::CHECKED, checked);
        if let Some(fill) = fill {
            let style = format!("width: {}%", format_number((share * 100.0 * 1000.0).round() / 1000.0));
            self.set_attr(fill, "style", Some(&style));
        }
    }

    /// The radio buttons in `node`'s group, in document order, `node`'s own included: those with its `name` in
    /// its `form` (or none). A radio button with no name is a group of its own.
    /// The checked radio button of `node`'s group, when `node` is a radio button and one of its group is.
    pub(crate) fn checked_radio(&self, node: NodeId) -> Option<NodeId> {
        if self.control_kind(node)? != Kind::Radio {
            return None;
        }
        self.group_of(node)
            .into_iter()
            .map(|j| self.controls.list[j].node)
            .find(|&n| self.checked(n) == Some(true))
    }

    fn group_of(&self, node: NodeId) -> Vec<usize> {
        let name = self.attr(node, "name").filter(|n| !n.is_empty());
        let form = self.form_of(node);
        self.controls
            .list
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.kind == Kind::Radio
                    && (c.node == node
                        || name.is_some_and(|n| self.attr(c.node, "name") == Some(n) && self.form_of(c.node) == form))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The nearest `form` element `node` is in.
    pub(crate) fn form_of(&self, node: NodeId) -> Option<NodeId> {
        let form = self.atoms.get("form")?;
        self.tree
            .ancestors(node)
            .find(|&n| self.tree.element(n).is_some_and(|e| e.tag == form))
    }

    /// Takes in a change to an attribute of a control.
    pub(crate) fn control_attr_changed(&mut self, node: NodeId, name: &str) {
        let Some(i) = self.control_index(node) else { return };
        match name {
            "checked" => {
                let on = self.attr(node, "checked").is_some();
                self.set_control_checked(i, on);
            }
            "value" => {
                let v = self.attr(node, "value");
                let v = match (self.controls.list[i].kind, v) {
                    (Kind::Range, v) => v.unwrap_or("").to_owned(),
                    (_, v) => v.unwrap_or("on").to_owned(),
                };
                self.set_control_value(i, &v);
            }
            "min" | "max" | "step" => {
                self.read_bounds(i);
                self.show_control(i);
            }
            _ => {}
        }
    }

    /// Whether `node` is a checkbox or radio button and checked; `None` when it's neither.
    pub fn checked(&self, node: NodeId) -> Option<bool> {
        let c = self.controls.list.iter().find(|c| c.node == node)?;
        (c.kind != Kind::Range).then_some(c.checked)
    }

    /// Checks or unchecks a checkbox or radio button, as a script would; checking a radio button unchecks the
    /// others of its group. Returns whether it changed.
    pub fn set_checked(&mut self, node: NodeId, on: bool) -> bool {
        self.control_index(node)
            .is_some_and(|i| self.set_control_checked(i, on))
    }

    /// A control's value: a slider's number as text, or a checkbox's or radio button's `value` (`on` without one).
    pub(crate) fn control_value(&self, node: NodeId) -> Option<&str> {
        self.controls
            .list
            .iter()
            .find(|c| c.node == node)
            .map(|c| c.text.as_str())
    }

    /// Sets a control's value from text: see [`Document::set_value`].
    pub(crate) fn set_control_value_of(&mut self, node: NodeId, value: &str) -> bool {
        self.control_index(node)
            .is_some_and(|i| self.set_control_value(i, value))
    }

    /// A slider's bounds and step, and its value, as numbers: `(min, max, step, value)`, with a step of 0 for
    /// `step="any"`. `None` when `node` isn't a slider.
    pub fn range(&self, node: NodeId) -> Option<(f64, f64, f64, f64)> {
        let c = self
            .controls
            .list
            .iter()
            .find(|c| c.node == node && c.kind == Kind::Range)?;
        Some((c.span.min, c.span.max, c.span.step, c.span.value))
    }

    /// What activating `node` does when it's a control, or a `<label>` for one: toggles a checkbox, checks a
    /// radio button. `None` when it's neither, for the caller to go on up the tree.
    pub(crate) fn activate_control(&mut self, node: NodeId) -> Option<KeyOutcome> {
        let target = match self.control_index(node) {
            Some(_) => node,
            None => self.label_target(node)?,
        };
        let i = self.control_index(target)?;
        if self.attr(target, "disabled").is_some() {
            return Some(KeyOutcome::Ignored);
        }
        let c = &self.controls.list[i];
        let changed = match c.kind {
            Kind::Check => self.set_control_checked(i, !c.checked),
            Kind::Radio => self.set_control_checked(i, true),
            Kind::Range => return Some(KeyOutcome::Ignored),
        };
        Some(if changed {
            KeyOutcome::Edited(target)
        } else {
            KeyOutcome::Pressed
        })
    }

    /// The checkbox or radio button `label` element `node` names with `for`, or else the first it holds.
    pub(crate) fn label_target(&self, node: NodeId) -> Option<NodeId> {
        let label = self.atoms.get("label")?;
        if self.tree.element(node)?.tag != label {
            return None;
        }
        let checks = |n: NodeId| self.control_kind(n).is_some_and(|k| k != Kind::Range);
        if let Some(id) = self.attr(node, "for") {
            return self.element_by_id(id).filter(|&n| checks(n));
        }
        self.tree.descendants(node).find(|&n| checks(n))
    }

    /// Whether `node` is a checkbox or radio button, which Space presses as it does a button.
    pub(crate) fn is_check(&self, node: NodeId) -> bool {
        self.control_kind(node).is_some_and(|k| k != Kind::Range)
    }

    /// What a key does to the control `node` that has the focus: moves a slider, or the check through a radio
    /// group (focusing the radio button checked). `None` when the key isn't the control's.
    pub(crate) fn control_key(&mut self, node: NodeId, key: Key) -> Option<KeyOutcome> {
        let i = self.control_index(node)?;
        if self.attr(node, "disabled").is_some() {
            return None;
        }
        match self.controls.list[i].kind {
            Kind::Check => None,
            Kind::Radio => {
                let back = match key {
                    Key::Up | Key::Left => true,
                    Key::Down | Key::Right => false,
                    _ => return None,
                };
                let group: Vec<usize> = self
                    .group_of(node)
                    .into_iter()
                    .filter(|&j| {
                        let n = self.controls.list[j].node;
                        j == i || (self.attr(n, "disabled").is_none() && self.is_focusable(n))
                    })
                    .collect();
                let at = group.iter().position(|&j| j == i)?;
                let next = if back {
                    group[(at + group.len() - 1) % group.len()]
                } else {
                    group[(at + 1) % group.len()]
                };
                let to = self.controls.list[next].node;
                self.set_control_checked(next, true);
                Some(KeyOutcome::Edited(to))
            }
            Kind::Range => {
                let s = self.controls.list[i].span;
                let step = if s.step > 0.0 { s.step } else { (s.max - s.min) / 100.0 };
                let page = ((s.max - s.min) / 10.0).max(step);
                let v = match key {
                    Key::Left | Key::Down => s.value - step,
                    Key::Right | Key::Up => s.value + step,
                    Key::PageDown => s.value - page,
                    Key::PageUp => s.value + page,
                    Key::Home => s.min,
                    Key::End => s.max,
                    _ => return None,
                };
                let v = s.fit(v);
                Some(if self.set_range(i, v) {
                    KeyOutcome::Edited(node)
                } else {
                    KeyOutcome::Pressed
                })
            }
        }
    }

    /// The slider `node` is in (or is), if any.
    pub(crate) fn range_at(&self, node: NodeId) -> Option<NodeId> {
        std::iter::once(node)
            .chain(self.tree.ancestors(node))
            .find(|&n| self.control_kind(n) == Some(Kind::Range))
            .filter(|&n| self.attr(n, "disabled").is_none())
    }

    /// Moves slider `node` to where page point (`x`, `y`) is along its track. Returns whether it moved.
    pub(crate) fn range_to(&mut self, node: NodeId, x: f32, y: f32) -> bool {
        let Some(i) = self.control_index(node) else {
            return false;
        };
        let track = self.controls.list[i].part;
        let Some((share, _)) = self.fraction_in(track, x, y) else {
            return false;
        };
        let s = self.controls.list[i].span;
        let v = s.fit(s.min + f64::from(share) * (s.max - s.min));
        self.set_range(i, v)
    }
}

/// A number as HTML writes a slider's value: the shortest text that reads back as it, with no `.0`.
fn format_number(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    format!("{v}")
}

#[cfg(test)]
mod tests;

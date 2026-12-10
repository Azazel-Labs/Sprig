//! What a box was asked and answered: stretched widths, envelopes and the records that let a box skip its layout.

use super::*;

impl Boxes {
    /// Forgets how leaf `n` and the boxes holding it stretch: its text changed, and they kept what they
    /// measured.
    pub(crate) fn unstretch_up(&mut self, n: NodeId) {
        let mut next = Some(n);
        while let Some(m) = next {
            self.unstretch(index(m));
            next = self.nodes[index(m)].parent;
        }
    }

    /// Keeps what box `n` was just laid out with if it's of a fixed size, to lay it out again on its own; lets
    /// go of what it kept if not.
    pub(crate) fn keep_input(&mut self, n: NodeId, input: LayoutInput) {
        let i = index(n);
        let kept = self.nodes[i].input;
        if fixed_size(&self.styles[self.style_of[i] as usize]) {
            if kept != NONE {
                self.inputs[kept as usize] = input;
            } else if let Some(k) = self.free_inputs.pop() {
                self.inputs[k as usize] = input;
                self.nodes[i].input = k;
            } else {
                self.nodes[i].input = self.inputs.len() as u32;
                self.inputs.push(input);
            }
        } else if kept != NONE {
            self.free_inputs.push(kept);
            self.nodes[i].input = NONE;
        }
    }

    /// Forgets how box `i` stretches.
    pub(crate) fn unstretch(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        node.stretch_from = f32::INFINITY;
        let e = std::mem::replace(&mut node.elastic, NONE);
        if e != NONE {
            self.free_elastics.push(e);
        }
    }

    /// Notes how block `n`, just laid out from `input` as `output`, lays out at other widths it may be given.
    pub(crate) fn elastic(&mut self, n: NodeId, input: &LayoutInput, output: &LayoutOutput) {
        let i = index(n);
        let Some(width) = input.known_dimensions.width else {
            self.unstretch(i);
            return;
        };
        let from = self.stretches_from(n, width);
        if from == f32::INFINITY {
            self.unstretch(i);
            return;
        }
        let record = Elastic {
            input: *input,
            output: output.clone(),
            width,
        };
        let e = match self.nodes[i].elastic {
            NONE => match self.free_elastics.pop() {
                Some(e) => {
                    self.elastics[e as usize] = record;
                    e
                }
                None => {
                    self.elastics.push(record);
                    (self.elastics.len() - 1) as u32
                }
            },
            e => {
                self.elastics[e as usize] = record;
                e
            }
        };
        let node = &mut self.nodes[i];
        (node.stretch_from, node.elastic) = (from, e);
    }

    /// The narrowest block `n`, just laid out `width` wide, may be given and lay out alike: with the boxes in it
    /// where they are, as tall, and as much narrower or wider as it is. That's so when each box in it in flow
    /// either stretches across it from its content edge and lays out alike itself from some width on (see
    /// [`Node::stretch_from`]), or is a leaf as wide as its content (see [`holds_width`]) with room to spare,
    /// and nothing depends on its width otherwise: percentages, auto margins across, boxes out of flow, or
    /// layout of another kind. Infinity when it isn't.
    pub(crate) fn stretches_from(&self, n: NodeId, width: f32) -> f32 {
        // Floats are placed by the width there is, and push what follows them about. Right to left, boxes are
        // placed from the right edge, which moves with the width.
        if self.floaters > 0 || self.style_at(n).direction == sprig_flow::Direction::Rtl {
            return f32::INFINITY;
        }
        let Some((left, across)) = fixed_edges(self.style_at(n)) else {
            return f32::INFINITY;
        };
        let inner = width - across;
        let mut from = 0.0f32;
        let mut any = false;
        for &k in self.kids_of(n) {
            let ks = self.style_at(k);
            if ks.display == sprig_flow::Display::None {
                continue;
            }
            let leaf = self.nodes[index(k)].len == 0;
            let unlimited = sprig_flow::LengthPercentageAuto::auto();
            let placed = !ks.position.is_out_of_flow()
                && ks.min_size.width == unlimited
                && ks.max_size.width == unlimited
                && [ks.inset.left, ks.inset.right, ks.inset.top, ks.inset.bottom] == [unlimited; 4]
                && [ks.margin.left, ks.margin.right]
                    .iter()
                    .all(|m| tag(m.into_raw()) == LENGTH)
                && [ks.margin.top, ks.margin.bottom]
                    .iter()
                    .all(|m| matches!(tag(m.into_raw()), LENGTH | AUTO));
            let l = &self.layouts[index(k)];
            let margins = l.margin.left + l.margin.right;
            if !placed || (l.location.x - l.margin.left - left).abs() > SAME {
                return f32::INFINITY;
            }
            if holds_width(ks, leaf) {
                // As wide as its content while that fits: so it stays from there on, and is narrowed with less
                // room. A box given all the room there was may be narrowed already.
                if l.size.width + margins > inner - SAME {
                    return f32::INFINITY;
                }
                from = from.max(l.size.width + margins + SAME);
            } else {
                let k_from = self.nodes[index(k)].stretch_from;
                let stretches = (leaf || ks.display == sprig_flow::Display::Block)
                    && ks.size.width == sprig_flow::Dimension::auto();
                if !stretches || k_from == f32::INFINITY || (l.size.width + margins - inner).abs() > SAME {
                    return f32::INFINITY;
                }
                from = from.max(k_from + margins);
            }
            any = true;
        }
        if any { from + across } else { f32::INFINITY }
    }

    /// Block `n` laid out from `input` as it last was from its [`Elastic`] record, at another width it holds
    /// for; `None` when it doesn't hold. Laying it out (rather than measuring it) widens or narrows the boxes
    /// inside it to match.
    pub(crate) fn stretched(&mut self, n: NodeId, input: &LayoutInput) -> Option<LayoutOutput> {
        let i = index(n);
        let e = self.nodes[i].elastic;
        let width = input.known_dimensions.width?;
        if e == NONE || width < self.nodes[i].stretch_from {
            return None;
        }
        let record = &self.elastics[e as usize];
        let old = &record.input;
        let alike = matches!(input.run_mode, RunMode::PerformLayout | RunMode::ComputeSize)
            && input.sizing_mode == old.sizing_mode
            && input.known_dimensions.height == old.known_dimensions.height
            && input.known_dimensions_are_definite == old.known_dimensions_are_definite
            && input.parent_size.height == old.parent_size.height
            && input.available_space.height == old.available_space.height
            && input.vertical_margins_are_collapsible == old.vertical_margins_are_collapsible;
        if !alike {
            return None;
        }
        let mut output = record.output.clone();
        output.size.width = width;
        if input.run_mode == RunMode::PerformLayout {
            let shift = width - record.width;
            self.elastics[e as usize].width = width;
            self.shift_widths(n, shift);
        }
        #[cfg(test)]
        {
            self.stretched += 1;
        }
        Some(output)
    }

    /// Widens every box inside `n` by `shift`, as each stretches across the box holding it (bar those as wide as
    /// their content, which stay as they are), and has them measure afresh when next asked anything else.
    pub(crate) fn shift_widths(&mut self, n: NodeId, shift: f32) {
        let mut walk = std::mem::take(&mut self.walk);
        walk.clear();
        walk.extend_from_slice(self.kids_of(n));
        while let Some(d) = walk.pop() {
            let i = index(d);
            let style = self.style_at(d);
            if style.display == sprig_flow::Display::None || holds_width(style, self.nodes[i].len == 0) {
                continue;
            }
            let l = &mut self.layouts[i];
            l.size.width += shift;
            if self.track {
                self.changed.push(d);
            }
            self.clear_cache(i);
            self.forget_asked(i);
            let e = std::mem::replace(&mut self.nodes[i].elastic, NONE);
            if e != NONE {
                self.free_elastics.push(e);
            }
            let node = &mut self.nodes[i];
            node.widths = Widths::None;
            let input = std::mem::replace(&mut node.input, NONE);
            if input != NONE {
                self.free_inputs.push(input);
            }
            let (at, len) = (node.at as usize, node.len as usize);
            walk.extend_from_slice(&self.kids[at..at + len]);
        }
        self.walk = walk;
    }

    /// Lets go of leaf node `i`'s records.
    pub(crate) fn forget_asked(&mut self, i: usize) {
        let node = &mut self.nodes[i];
        let (first, mut last) = (node.asked, node.asked);
        (node.asked, node.asked_len, node.full) = (NONE, 0, false);
        node.envelope = None;
        if first == NONE {
            return;
        }
        while self.asked[last as usize].next != NONE {
            last = self.asked[last as usize].next;
        }
        self.asked[last as usize].next = self.free;
        self.free = first;
    }

    /// Keeps what leaf `n` is asked from now on, for [`Boxes::asked`].
    pub(crate) fn watch(&mut self, n: NodeId) {
        self.nodes[index(n)].watched = true;
    }

    /// Records that leaf node `i` answered `input` with `output`, if it's watched.
    pub(crate) fn record(&mut self, i: usize, input: LayoutInput, output: &LayoutOutput) {
        let node = &mut self.nodes[i];
        if node.full || !node.watched {
            node.envelope = None;
            return;
        }
        // An answer a record can't keep (which a leaf's layout doesn't give) leaves it nothing to answer from.
        let Some(answer) = Answer::of(output) else {
            self.forget_asked(i);
            self.nodes[i].full = true;
            return;
        };
        let mut at = node.asked;
        while at != NONE {
            let r = &mut self.asked[at as usize];
            if r.input == input {
                // A question it was asked before, answered the same, leaves its records as they are, and what new
                // text may measure as with them (it's asked again each time, past sprig-flow's cache: see
                // [`View::child_layout`]).
                if r.output != answer {
                    r.output = answer;
                    node.envelope = None;
                }
                return;
            }
            at = r.next;
        }
        // Its records may answer otherwise from now on. (Its answers to them may be older than its text: see
        // [`Boxes::kept_answers`].)
        node.envelope = None;
        if node.asked_len == ASKED {
            self.forget_asked(i);
            self.nodes[i].full = true;
            return;
        }
        let record = Asked {
            input,
            output: answer,
            next: node.asked,
        };
        let at = if self.free == NONE {
            self.asked.push(record);
            self.asked.len() as u32 - 1
        } else {
            let at = self.free;
            self.free = self.asked[at as usize].next;
            self.asked[at as usize] = record;
            at
        };
        let node = &mut self.nodes[i];
        node.asked = at;
        node.asked_len += 1;
    }
}

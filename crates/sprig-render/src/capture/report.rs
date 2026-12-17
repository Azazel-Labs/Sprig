//! A capture in words: what the CPU did and why, a draw, a pixel's stack, the findings. What the inspector's
//! Frame section and `sprig capture` print.

use super::*;
use std::fmt::Write as _;

fn ms(d: std::time::Duration) -> String {
    format!("{:.3}", d.as_secs_f64() * 1000.0)
}

fn rgba(c: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
}

impl FrameCapture {
    /// The frame in a few lines: its size and draws, what its update did and why, what the renderer did, and
    /// the frame history's paths.
    pub fn summary(&self) -> String {
        let mut out = String::new();
        let p = &self.page;
        let s = &self.table.stats;
        _ = writeln!(
            out,
            "{}x{} px at {}x, clock {:.3} s: {} commands, {} draws in {} calls over {} passes",
            self.size.0,
            self.size.1,
            p.scale,
            p.time,
            p.list.list.cmds.len(),
            self.table.draws.len(),
            s.draws,
            s.render_passes
        );
        _ = writeln!(
            out,
            "GPU estimate: {} fragments over {} pixels ({:.2}x overdraw), {} in layers; cost {:.0} fill fragments",
            s.fragments,
            s.pixels,
            s.overdraw(),
            s.layer_pixels,
            self.table.cost()
        );
        let left = |why: LeftOut| self.table.draws.iter().filter(|d| d.left_out == why).count();
        let (hidden, kept) = (left(LeftOut::Hidden), left(LeftOut::KeptLayer));
        let plain = self.table.clips.iter().filter(|c| c.kind == ClipKind::Plain).count();
        if hidden + kept + plain > 0 {
            _ = writeln!(
                out,
                "Already skipped by the renderer: {hidden} draws hidden under opaque ones, {kept} in layers it keeps, \
                 {plain} plain clips the shader passes over"
            );
        }
        let Some(r) = p.record() else {
            out.push_str("No frame history: Document::set_frame_history was off.\n");
            return out;
        };
        let t = &r.timings;
        _ = writeln!(
            out,
            "Frame {}: update {} ms: style {}, animate {}, layout {}, paint {}, other {}",
            r.frame,
            ms(t.total),
            ms(t.style),
            ms(t.animate),
            ms(t.layout),
            ms(t.paint),
            ms(t.other())
        );
        match r.fallback {
            Some(f) if f.fix().is_empty() => _ = writeln!(out, "Paint: {} because {}", r.path.name(), f.why()),
            Some(f) => _ = writeln!(out, "Paint: {} because {}; {}", r.path.name(), f.why(), f.fix()),
            None => _ = writeln!(out, "Paint: {}", r.path.name()),
        }
        if let Some(d) = &p.detail {
            for (i, (path, why)) in d.passes.iter().enumerate().skip(1) {
                match why {
                    Some(f) => _ = writeln!(out, "  pass {}: {} because {}", i + 1, path.name(), f.why()),
                    None => _ = writeln!(out, "  pass {}: {}", i + 1, path.name()),
                }
            }
        }
        _ = writeln!(
            out,
            "Restyled {} (by class {}, state {}, other {}), relaid {}, text laid out in {}, repainted {}, scrolled {}, \
             moved {}; {} of {} commands changed{}",
            r.restyled,
            r.class_causes,
            r.state_causes,
            r.other_causes,
            r.relaid,
            r.texts,
            r.repainted,
            r.scrolled,
            r.translated,
            r.changed,
            r.cmds,
            if r.resized { "; the viewport changed size" } else { "" }
        );
        for (e, why) in p.causes.iter().take(8) {
            let who = p.elements.get(*e as usize).map_or("?", |e| e.label.as_str());
            _ = writeln!(out, "  restyled {who}: {why}");
        }
        if p.causes.len() > 8 {
            _ = writeln!(out, "  and {} more", p.causes.len() - 8);
        }
        match r.render {
            Some(n) => {
                _ = write!(
                    out,
                    "Renderer: {}, {} bytes uploaded, {} instances",
                    n.path, n.uploaded, n.instances
                );
                match n.fallback.and_then(RenderFallback::from_name) {
                    Some(f) => _ = writeln!(out, ", built again because {}", f.why()),
                    None => out.push('\n'),
                }
            }
            None => out.push_str("Renderer: not reported (the host didn't call Document::note_render)\n"),
        }
        // The history: how often each path was taken, and the slowest update.
        let mut paths: Vec<(&str, u32)> = Vec::new();
        for h in &p.history {
            match paths.iter_mut().find(|(n, _)| *n == h.path.name()) {
                Some(e) => e.1 += 1,
                None => paths.push((h.path.name(), 1)),
            }
        }
        let slowest = p.history.iter().max_by_key(|h| h.timings.total);
        _ = write!(out, "Last {} frames:", p.history.len());
        for (name, n) in paths {
            _ = write!(out, " {name} {n},");
        }
        out.pop();
        if let Some(h) = slowest {
            _ = write!(
                out,
                "; slowest update {} ms (frame {}, {})",
                ms(h.timings.total),
                h.frame,
                h.path.name()
            );
        }
        out.push('\n');
        out
    }

    /// Draw `n` in a line: its index, kind, element, fragments and cost.
    pub fn draw_line(&self, n: usize) -> String {
        let Some(d) = self.table.draws.get(n) else {
            return String::new();
        };
        let who = self.element_of_draw(d).map_or("", |e| e.label.as_str());
        format!(
            "#{n} {} {who} \u{b7} {} frags \u{b7} {}",
            d.kind_name(),
            d.fragments,
            match d.left_out {
                LeftOut::No => format!("cost {:.0}", d.cost()),
                LeftOut::Hidden => "hidden".into(),
                LeftOut::KeptLayer => "kept".into(),
            }
        )
    }

    /// Draw `n` in full: where it is, what it costs, its clips, its color, and the element and declarations it's
    /// drawn for.
    pub fn describe_draw(&self, n: usize) -> String {
        let Some(d) = self.table.draws.get(n) else {
            return format!("No draw {n}: the frame has {}.", self.table.draws.len());
        };
        let mut out = String::new();
        let q = d.quad;
        _ = writeln!(
            out,
            "Draw {n} of {}: {} in call {}, pass {}{}",
            self.table.draws.len(),
            d.kind_name(),
            d.call,
            d.pass,
            if d.source != NONE {
                format!(", compositing pass {}", d.source)
            } else {
                String::new()
            }
        );
        _ = writeln!(
            out,
            "Quad {:.0}x{:.0} at {:.0}, {:.0}: {} fragments, cost {:.0} ({:.2} a fragment)",
            q[2] - q[0],
            q[3] - q[1],
            q[0],
            q[1],
            d.fragments,
            d.cost(),
            d.cost_per_fragment()
        );
        if !d.drawn() {
            _ = writeln!(out, "Left out: {}, so it costs nothing", d.left_out.why());
        }
        _ = writeln!(
            out,
            "Color {} at alpha {:.2}{}",
            rgba(d.color.to_le_bytes()),
            d.alpha,
            if d.opaque { ", opaque" } else { "" }
        );
        if d.stops + d.taps > 0 {
            _ = writeln!(out, "{} gradient stops, {} blur taps a fragment", d.stops, d.taps);
        }
        _ = writeln!(
            out,
            "Tested against {} clips, {} of which trim it",
            d.clip_depth, d.trimming
        );
        for (i, c) in self.table.clip_chain(d.clip) {
            let owner = self.page.element_of(c.cmd as usize).map_or("", |e| e.label.as_str());
            let skipped = d.clip_depth == 0 && c.tested();
            let idle = !skipped && c.tested() && c.holds(d.raw);
            _ = writeln!(
                out,
                "  clip {i}: {} {owner}{}",
                c.kind.name(),
                if idle {
                    " (trims nothing here)"
                } else if c.kind == ClipKind::Plain || skipped {
                    " (the shader skips it)"
                } else {
                    ""
                }
            );
        }
        match self.element_of_draw(d) {
            Some(e) => {
                _ = writeln!(out, "For {}", e.path);
                if let Some(site) = &e.site {
                    _ = writeln!(out, "  made at {site}");
                }
                for decl in &e.declarations {
                    _ = writeln!(out, "  {} ({})", decl.text, decl.site);
                }
            }
            None => out.push_str("For no element (the canvas, or the renderer's own)\n"),
        }
        out
    }

    /// Pixel (`x`, `y`)'s stack in words, bottom to top.
    pub fn describe_pixel(&self, x: u32, y: u32) -> String {
        let stack = self.pixel_stack(x, y);
        let mut out = format!(
            "Pixel {x}, {y}: {} commands shade it, {} draws\n",
            stack.len(),
            stack.iter().map(|l| l.draws).sum::<u32>()
        );
        for l in &stack {
            let who = self
                .page
                .element_of(l.cmd as usize)
                .map_or("(no element)", |e| e.label.as_str());
            _ = writeln!(
                out,
                "  draw {} {} {who}: {} -> {}{}{} \u{b7} cost {:.0}",
                l.draw,
                l.kind,
                rgba(l.before),
                rgba(l.after),
                l.coverage
                    .map_or(String::new(), |c| format!(", covers {:.0}%", c * 100.0)),
                if l.changed() { "" } else { ", no change" },
                l.cost
            );
        }
        out
    }

    /// The findings in words, costliest first, numbered.
    pub fn describe_findings(&self) -> String {
        let findings = self.findings();
        if findings.is_empty() {
            return "No findings.\n".into();
        }
        let mut out = String::new();
        for (i, f) in findings.iter().enumerate() {
            _ = writeln!(
                out,
                "{}. {} [{}, ~{:.1} us]",
                i + 1,
                f.title,
                f.kind.name(),
                f.estimate_us()
            );
            _ = writeln!(out, "   {}", f.detail);
            if !f.draws.is_empty() {
                let shown: Vec<String> = f.draws.iter().take(8).map(|d| d.to_string()).collect();
                _ = writeln!(
                    out,
                    "   draws {}{}",
                    shown.join(", "),
                    if f.draws.len() > 8 {
                        format!(" and {} more", f.draws.len() - 8)
                    } else {
                        String::new()
                    }
                );
            }
        }
        out
    }
}

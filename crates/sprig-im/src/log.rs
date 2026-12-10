//! Log and console panels: any number of lines, only those in view built.

use crate::{Kind, Ui};

/// How much a log line says: its color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Level {
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl Level {
    /// Its class on a log line.
    pub fn class(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// A line's height before the first is drawn to measure.
const LINE: f32 = 20.0;

impl Ui<'_> {
    /// A log of `lines`, each shown as `show` writes it, with its level's color: only the lines in view are
    /// built, so a log of a hundred thousand lines costs what a screenful does. It keeps to the end as lines come
    /// while it's scrolled to the end.
    #[track_caller]
    pub fn log<T>(&mut self, id: &str, lines: &[T], show: impl Fn(&T) -> (Level, &str)) {
        let s = self.widget(Kind::Log, Some(id));
        let node = self.slot(s).node;
        // The line height and the view, as last drawn.
        let first = self.slot(s).children.get(1).map(|&c| self.slot(c).node);
        let line = first
            .and_then(|n| self.doc.drawn_rect(n))
            .map_or(LINE, |r| r.h)
            .max(1.0);
        let view = self.doc.drawn_rect(node).map_or(0.0, |r| r.h);
        let total = lines.len() as f32 * line;
        let (_, mut top) = self.doc.scroll_offset(node);
        let range = self.doc.scroll_range(node).map(|r| r.1);
        let st = self.stored(s);
        // Kept to the end: at first, while scrolled to the end, and while it was kept there and nothing scrolled it
        // up since (its end grows a frame after lines come, as it's laid out).
        let stick = st.since == 0 || range.is_some_and(|r| top >= r - line * 0.5) || (st.open && top >= st.pos.1 - 0.5);
        st.since = 1;
        st.open = stick;
        if stick && view > 0.0 {
            self.doc.scroll_to(node, (0.0, (total - view).max(0.0)));
            top = self.doc.scroll_offset(node).1;
        }
        self.stored(s).pos.1 = top;
        let from = ((top / line).floor().max(0.0) as usize).min(lines.len());
        let to = (from + (view / line).ceil() as usize + 2).min(lines.len());
        self.inside(s, |ui| {
            ui.space(from as f32 * line);
            for (i, item) in lines[from..to].iter().enumerate() {
                let (level, text) = show(item);
                ui.id(i);
                let l = ui.widget(Kind::LogLine, None);
                ui.set_label(l, text);
                let n = ui.slot(l).node;
                for other in [Level::Debug, Level::Info, Level::Warn, Level::Error] {
                    ui.doc.set_class(n, other.class(), other == level);
                }
            }
            ui.space((lines.len() - to) as f32 * line);
        });
    }
}

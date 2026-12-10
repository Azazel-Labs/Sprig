//! Retained widgets: the tree is built once, with the `ui!` macro, and follows values in Rust (`Var`s) from then
//! on. A write to a `Var` changes only what read it; a frame where nothing was written runs nothing. A `for`
//! keeps a row per quest, keyed by its id, so finishing one moves nothing else, and an `if` builds its part only
//! while the condition holds.
//!
//! There's no markup: the board is the whole page, in an empty `Document::new()`. The widgets are the same `sp-`
//! elements as immediate mode's, styled by the built-in theme; the app's own look (the plain `div.quest` and
//! `span.reward` elements, the green accent) is a style sheet it hands the page from Rust, written as CSS in a `css!`
//! block, which checks it as it compiles: a misspelled property is a compile error. The accent's color picker
//! sets the theme's accent as the board's own style, and the ledger is a table that sorts and sizes its columns.

use std::fmt::Write;

use sprig::Document;
use sprig::components::write_css;
use sprig::css;
use sprig::widgets::{Column, TableVars, Ui, Var, ui};

#[derive(Clone, PartialEq)]
pub struct Quest {
    id: u32,
    title: String,
    reward: u32,
    done: bool,
}

pub struct WidgetsDemo {
    ui: Ui,
}

impl WidgetsDemo {
    /// Builds the UI, once, as the whole page: an empty [`Document::new`] is all it needs.
    pub fn new(doc: &mut Document) -> WidgetsDemo {
        let mut ui = Ui::new(doc);
        // The app's own styles, beside the theme's: CSS, checked as this compiles.
        doc.set_stylesheet(
            "quests.css",
            css! {
                body.sp-root {
                    // The theme's widgets take their accent from these.
                    --sp-accent: #3fcf8e;
                    --sp-accent-soft: rgba(62, 207, 142, 0.25);
                    background: linear-gradient(160deg, #1b2a22, #0d120f);
                }
                // The window starts 20px in, with a translate that dragging its title changes.
                body > .sp-window { left: 12px; top: 8px; width: 380px }
                .sp-table { height: 150px; flex: none }
                .gold { color: #ffd166; font-weight: 700; margin-right: auto }
                .quest {
                    display: flex;
                    align-items: center;
                    gap: 10px;
                    padding: 6px 8px;
                    border-radius: 6px;
                    background: #ffffff0a;
                    transition: background-color 0.3s, opacity 0.3s;
                }
                .quest:hover { background: #ffffff14 }
                .quest .title { flex: 1 }
                .quest .reward { color: #ffd166 }
                .quest.done { opacity: 0.5 }
                .quest.done .title { text-decoration: line-through }
            },
        );
        let app = ui.root();

        let quest = |id, title: &str, reward| Quest {
            id,
            title: title.into(),
            reward,
            done: false,
        };
        let quests: Var<Vec<Quest>> = ui.var(vec![
            quest(1, "Clear the cellar of rats", 15),
            quest(2, "Deliver the miller's letter", 25),
            quest(3, "Find the lost amulet", 80),
        ]);
        let gold = ui.var(40u32);
        let title = ui.var(String::from("Escort the caravan"));
        let show_done = ui.var(true);
        let next_id = ui.var(4u32);
        let accent = ui.var([0.25f32, 0.81, 0.56]);
        let ledger = TableVars::new(&ui, vec![Column::new("Quest", 200.0), Column::new("Reward", 80.0)]);

        let board = ui.window(doc, app, "Quest board");
        ui! { &mut ui, doc, board; [quests, gold, title, show_done, next_id, accent]
            row() {
                span.gold { text("{} gold", gold.get()) }
                text("{} of {} done",
                    quests.get().iter().filter(|x| x.done).count(),
                    quests.get().len())
            }
            progress(done_share(&quests.get()))
            checkbox("Show finished quests", show_done)
            separator()
            for q in quests by q.id {
                if show_done.get() || !q.get().done {
                    div.quest(class:done = q.get().done) {
                        span.title { text("{}", q.get().title) }
                        span.reward { text("{} g", q.get().reward) }
                        if !q.get().done {
                            button("Complete") => {
                                let id = q.get().id;
                                let mut reward = 0;
                                quests.update(|all| {
                                    for x in all.iter_mut().filter(|x| x.id == id) {
                                        x.done = true;
                                        reward = x.reward;
                                    }
                                });
                                gold.update(|g| *g += reward);
                            }
                        }
                    }
                }
            }
            separator()
            field("New quest", title)
            row() {
                button("Post quest") => {
                    let name = title.get();
                    if !name.trim().is_empty() {
                        let id = next_id.get();
                        next_id.set(id + 1);
                        quests.update(|all| all.push(Quest { id, title: name, reward: 10 + id * 5, done: false }));
                        title.set(String::new());
                    }
                }
                button("Clear finished") => quests.update(|all| all.retain(|x| !x.done))
            }
            separator()
            color3("Accent", accent)
        }
        // The ledger: every quest, sorted by the column whose heading was clicked.
        ui.table(
            doc,
            board,
            &quests,
            &ledger,
            |q, column, out| match column {
                0 => out.push_str(&q.title),
                _ => _ = write!(out, "{} g", q.reward),
            },
            |a, b, column| match column {
                0 => a.title.cmp(&b.title),
                _ => a.reward.cmp(&b.reward),
            },
        );
        // The accent picked is the theme's accent, set on the page's root.
        let mut style = String::new();
        ui.effect(doc, move |doc| {
            let [r, g, b] = accent.get();
            style.clear();
            style.push_str("--sp-accent: ");
            write_css([r, g, b, 1.0], &mut style);
            doc.set_attr(app, "style", Some(&style));
        });
        WidgetsDemo { ui }
    }
}

/// How much of the board is done, 0 to 1.
fn done_share(quests: &[Quest]) -> f32 {
    let done = quests.iter().filter(|x| x.done).count();
    done as f32 / quests.len().max(1) as f32
}

impl super::App for WidgetsDemo {
    /// Each frame, before the page's update: handles what the user did, then shows what changed.
    fn frame(&mut self, doc: &mut Document, _time: f64) {
        self.ui.update(doc);
    }
}

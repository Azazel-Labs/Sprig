//! Sprig's conformance suite: test pages a browser laid out, laid out again with Sprig, every box compared.
//!
//! The pages and what Chrome made of them come from Taffy's test fixtures (see `taffy/LICENSE`), imported by
//! `scripts/import-taffy-fixtures.py`: each page has a `#test-root` and four variants (border-box or content-box,
//! ltr or rtl, set by classes on `body`), and for each variant the border box of `#test-root` and of every element
//! in it, measured from its containing block with its edges rounded to whole pixels. Sprig loads each page with
//! its base style sheet and the Ahem font the pages' text is set in (every glyph a 1em square), in an 800x600
//! viewport like headless Chrome's, and measures the same boxes the same way.
#![warn(missing_docs)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use sprig::{Document, FaceInfo, Frame, NodeId, Rect, Severity, Viewport};

/// The variants of every page, in the order cases are named with: `<test>__<variant>`.
pub const VARIANTS: [&str; 4] = ["border_box_ltr", "content_box_ltr", "border_box_rtl", "content_box_rtl"];

/// The classes on `body` that make each of [`VARIANTS`].
const VARIANT_CLASSES: [&str; 4] = ["border-box ltr", "content-box ltr", "border-box rtl", "content-box rtl"];

/// The viewport the pages were measured in: headless Chrome's window.
const VIEWPORT: Viewport = Viewport {
    width: 800.0,
    height: 600.0,
    auto_height: false,
};

/// The suite's own directory: the pages, what they should look like, and the passing list.
pub fn home() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// A box and the boxes of the elements in it: `[x, y, width, height]` from its containing block's border box.
#[derive(Clone, Debug, PartialEq)]
pub struct Boxes {
    /// `[x, y, width, height]`.
    pub rect: [f32; 4],
    /// The boxes of its child elements, in document order.
    pub kids: Vec<Boxes>,
}

impl Boxes {
    /// Reads `x,y,w,h[<kid> <kid> ...]`, as the expectations are written.
    fn parse(s: &str) -> Option<Boxes> {
        let (b, rest) = Self::parse_one(s.trim())?;
        rest.is_empty().then_some(b)
    }

    fn parse_one(s: &str) -> Option<(Boxes, &str)> {
        let end = s.find(['[', ']', ' ']).unwrap_or(s.len());
        let mut rect = [0.0; 4];
        let mut parts = s[..end].split(',');
        for v in &mut rect {
            *v = parts.next()?.parse().ok()?;
        }
        if parts.next().is_some() {
            return None;
        }
        let mut rest = &s[end..];
        let mut kids = Vec::new();
        if let Some(inner) = rest.strip_prefix('[') {
            rest = inner;
            loop {
                rest = rest.trim_start();
                if let Some(after) = rest.strip_prefix(']') {
                    rest = after;
                    break;
                }
                let (kid, after) = Self::parse_one(rest)?;
                kids.push(kid);
                rest = after;
            }
        }
        Some((Boxes { rect, kids }, rest))
    }

    /// The largest difference between this and `other`, box by box, or infinity when they have different
    /// elements.
    pub fn worst_difference(&self, other: &Boxes) -> f32 {
        if self.kids.len() != other.kids.len() {
            return f32::INFINITY;
        }
        let here = (0..4).map(|i| (self.rect[i] - other.rect[i]).abs()).fold(0.0, f32::max);
        self.kids
            .iter()
            .zip(&other.kids)
            .map(|(a, b)| a.worst_difference(b))
            .fold(here, f32::max)
    }

    /// As JSON: `[x, y, w, h, [kids...]]`.
    pub fn write_json(&self, out: &mut String) {
        let [x, y, w, h] = self.rect;
        let _ = write!(out, "[{},{},{},{},[", num(x), num(y), num(w), num(h));
        for (i, k) in self.kids.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            k.write_json(out);
        }
        out.push_str("]]");
    }
}

/// A number as JSON to three decimals, without trailing zeros or a fraction when it has none.
fn num(v: f32) -> String {
    if !v.is_finite() {
        return "null".into();
    }
    // Rounding can leave no fraction (5.9996 is `6.000`), and `6.` isn't JSON.
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// One variant of one page, and what Chrome made of it.
#[derive(Clone, Debug)]
pub struct Case {
    /// The fixtures' group: `block`, `flex`, `grid`...
    pub group: String,
    /// The page's name, without `.html`.
    pub test: String,
    /// Which of [`VARIANTS`].
    pub variant: usize,
    /// The expectations are whole pixels (the edges rounded), rather than exact.
    pub rounded: bool,
    /// The boxes of `#test-root` and everything in it.
    pub expected: Boxes,
}

impl Case {
    /// `group/test__variant`, unique in the suite.
    pub fn name(&self) -> String {
        format!("{}/{}__{}", self.group, self.test, VARIANTS[self.variant])
    }
}

/// Reads every case in `taffy/expected`.
pub fn load(home: &Path) -> Result<Vec<Case>, String> {
    let dir = home.join("taffy").join("expected");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    files.sort();
    let mut cases = Vec::new();
    for file in files {
        let group = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let bad = || format!("{}:{}: can't read {line:?}", file.display(), n + 1);
            let mut parts = line.splitn(3, ' ');
            let (name, rounded, boxes) = (parts.next(), parts.next(), parts.next());
            let (Some(name), Some(rounded), Some(boxes)) = (name, rounded, boxes) else {
                return Err(bad());
            };
            let (test, variant) = name.rsplit_once("__").ok_or_else(bad)?;
            let variant = VARIANTS.iter().position(|v| *v == variant).ok_or_else(bad)?;
            cases.push(Case {
                group: group.clone(),
                test: test.to_string(),
                variant,
                rounded: rounded == "1",
                expected: Boxes::parse(boxes).ok_or_else(bad)?,
            });
        }
    }
    Ok(cases)
}

/// How a case came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Every box where Chrome put it.
    Pass,
    /// Every box within a pixel: rounding, most likely.
    Near,
    /// Some box further out, or a different set of elements.
    Fail,
    /// Sprig panicked.
    Crash,
}

impl Outcome {
    /// As the report writes it.
    pub fn name(self) -> &'static str {
        match self {
            Outcome::Pass => "pass",
            Outcome::Near => "near",
            Outcome::Fail => "fail",
            Outcome::Crash => "crash",
        }
    }
}

/// A case's result.
#[derive(Clone, Debug)]
pub struct CaseResult {
    /// How it came out.
    pub outcome: Outcome,
    /// The largest difference from Chrome's boxes, in pixels (infinite when the elements differ).
    pub worst: f32,
    /// Sprig's boxes, unless it crashed.
    pub actual: Option<Boxes>,
    /// What went wrong, for a crash or missing root.
    pub note: String,
    /// The warnings and errors Sprig reported for the page, as `code: message`.
    pub diagnostics: Vec<String>,
}

/// The suite's font: Ahem, every glyph a square 1em across (see `fonts/COPYING`).
pub fn ahem(home: &Path) -> Result<Vec<u8>, String> {
    let p = home.join("fonts").join("Ahem.ttf");
    std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
}

/// Runs `cases` on every core, each in a fresh document, returning their results in the same order.
pub fn run(home: &Path, cases: &[Case], font: &[u8]) -> Result<Vec<CaseResult>, String> {
    let fixtures = home.join("taffy").join("test_fixtures");
    let mut pages: HashMap<(&str, &str), String> = HashMap::new();
    for c in cases {
        if !pages.contains_key(&(c.group.as_str(), c.test.as_str())) {
            let p = fixtures.join(&c.group).join(format!("{}.html", c.test));
            let html = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            pages.insert((&c.group, &c.test), html);
        }
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<CaseResult>>> = Mutex::new(vec![None; cases.len()]);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    // A crash is a result; the default hook would print each one's backtrace.
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(case) = cases.get(i) else { break };
                    let html = &pages[&(case.group.as_str(), case.test.as_str())];
                    let dir = fixtures.join(&case.group);
                    let r = panic::catch_unwind(AssertUnwindSafe(|| run_case(&dir, case, html, font))).unwrap_or_else(
                        |p| CaseResult {
                            outcome: Outcome::Crash,
                            worst: f32::INFINITY,
                            actual: None,
                            note: panic_message(&p),
                            diagnostics: Vec::new(),
                        },
                    );
                    if let Ok(mut all) = results.lock() {
                        all[i] = Some(r);
                    }
                }
            });
        }
    });
    panic::set_hook(hook);
    let all = results.into_inner().map_err(|_| "a runner thread failed".to_string())?;
    Ok(all.into_iter().map(|r| r.expect("every case ran")).collect())
}

fn panic_message(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panicked".into())
}

/// Lays out one case's page and measures it.
fn run_case(dir: &Path, case: &Case, html: &str, font: &[u8]) -> CaseResult {
    let class = format!("<body class=\"{}\"", VARIANT_CLASSES[case.variant]);
    let page = html.replacen("<body", &class, 1);
    let mut doc = Document::from_html(&format!("{}/{}.html", case.group, case.test), &page);
    doc.load_links(dir);
    doc.add_font("ahem", font.to_vec(), FaceInfo::default());
    let frame = doc.frame(VIEWPORT);
    let mut diagnostics: Vec<String> = doc
        .diagnostics()
        .into_iter()
        .chain(frame.diagnostics.iter().cloned())
        .filter(|d| matches!(d.severity, Severity::Warning | Severity::Error))
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    diagnostics.sort();
    diagnostics.dedup();
    let Some(root) = doc.element_by_id("test-root") else {
        return CaseResult {
            outcome: Outcome::Fail,
            worst: f32::INFINITY,
            actual: None,
            note: "no #test-root".into(),
            diagnostics,
        };
    };
    let tree = doc.tree();
    let body = tree.ancestors(root).next();
    let body_rect = body.and_then(|b| frame.layout.box_of(b)).map_or(ZERO, |b| b.rect);
    let actual = measure(&doc, &frame, root, body_rect, case.rounded);
    let worst = case.expected.worst_difference(&actual);
    let outcome = if worst < if case.rounded { 0.01 } else { 0.1 } {
        Outcome::Pass
    } else if worst <= 1.0 {
        Outcome::Near
    } else {
        Outcome::Fail
    };
    CaseResult {
        outcome,
        worst,
        actual: Some(actual),
        note: if worst.is_infinite() {
            "different elements".into()
        } else {
            String::new()
        },
        diagnostics,
    }
}

const ZERO: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};

/// Rounds as JavaScript's `Math.round` does: halves up.
fn round(v: f32) -> f32 {
    (v + 0.5).floor()
}

/// The boxes of `node` and the elements in it, measured as the fixtures were: from the containing block's border
/// box (the parent's, as every element in the pages is positioned), with the edges rounded when `rounded`. An
/// element without a box measures as an empty one at the page's origin, as a browser's does.
fn measure(doc: &Document, frame: &Frame, node: NodeId, parent: Rect, rounded: bool) -> Boxes {
    let own = frame.layout.box_of(node).map(|b| b.rect);
    let rect = match own {
        Some(r) if rounded => [
            round(r.x) - round(parent.x),
            round(r.y) - round(parent.y),
            round(r.x + r.w) - round(r.x),
            round(r.y + r.h) - round(r.y),
        ],
        Some(r) => [r.x - parent.x, r.y - parent.y, r.w, r.h],
        None if rounded => [-round(parent.x), -round(parent.y), 0.0, 0.0],
        None => [-parent.x, -parent.y, 0.0, 0.0],
    };
    let tree = doc.tree();
    let kids = tree
        .children(node)
        .filter(|&c| tree.element(c).is_some())
        .map(|c| measure(doc, frame, c, own.unwrap_or(ZERO), rounded))
        .collect();
    Boxes { rect, kids }
}

/// Counts of each outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Cases counted.
    pub cases: usize,
    /// [`Outcome::Pass`].
    pub pass: usize,
    /// [`Outcome::Near`].
    pub near: usize,
    /// [`Outcome::Fail`].
    pub fail: usize,
    /// [`Outcome::Crash`].
    pub crash: usize,
}

impl Tally {
    /// Counts one more.
    pub fn add(&mut self, o: Outcome) {
        self.cases += 1;
        match o {
            Outcome::Pass => self.pass += 1,
            Outcome::Near => self.near += 1,
            Outcome::Fail => self.fail += 1,
            Outcome::Crash => self.crash += 1,
        }
    }

    /// The share that passed, in percent.
    pub fn percent(&self) -> f64 {
        if self.cases == 0 {
            0.0
        } else {
            100.0 * self.pass as f64 / self.cases as f64
        }
    }
}

/// The cases listed as passing in `passing.txt`.
pub fn passing_list(home: &Path) -> Vec<String> {
    std::fs::read_to_string(home.join("passing.txt"))
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// Writes `passing.txt`: every case that passed, sorted.
pub fn write_passing_list(home: &Path, cases: &[Case], results: &[CaseResult]) -> std::io::Result<usize> {
    let mut names: Vec<String> = cases
        .iter()
        .zip(results)
        .filter(|(_, r)| r.outcome == Outcome::Pass)
        .map(|(c, _)| c.name())
        .collect();
    names.sort();
    let mut text = String::from(
        "# Conformance cases Sprig passes; `cargo test -p sprig-conform` fails when one stops passing.\n\
         # Written by `cargo run -p sprig-conform --release -- --bless`.\n",
    );
    for n in &names {
        text.push_str(n);
        text.push('\n');
    }
    std::fs::write(home.join("passing.txt"), text)?;
    Ok(names.len())
}

/// The cases in `listed` that don't pass now.
pub fn regressions(listed: &[String], cases: &[Case], results: &[CaseResult]) -> Vec<String> {
    let passing: std::collections::HashSet<String> = cases
        .iter()
        .zip(results)
        .filter(|(_, r)| r.outcome == Outcome::Pass)
        .map(|(c, _)| c.name())
        .collect();
    let ran: std::collections::HashSet<String> = cases.iter().map(Case::name).collect();
    listed
        .iter()
        .filter(|n| ran.contains(*n) && !passing.contains(*n))
        .cloned()
        .collect()
}

/// The results as JSON, for the report: every case's name, variant, outcome and diagnostics (by index into a
/// shared list), and for those that didn't pass, both sets of boxes. `spec` is Sprig's language spec, for the
/// report's property coverage.
pub fn results_json(cases: &[Case], results: &[CaseResult], spec: &str, version: &str) -> String {
    let mut diags: Vec<&str> = results
        .iter()
        .flat_map(|r| r.diagnostics.iter().map(String::as_str))
        .collect();
    diags.sort_unstable();
    diags.dedup();
    let index: HashMap<&str, usize> = diags.iter().enumerate().map(|(i, d)| (*d, i)).collect();
    let mut out = String::new();
    let _ = write!(
        out,
        "{{\"version\":{},\"variants\":[",
        sprig::dom::json::string(version)
    );
    for (i, v) in VARIANTS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&sprig::dom::json::string(v));
    }
    out.push_str("],\"diagnostics\":[");
    for (i, d) in diags.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&sprig::dom::json::string(d));
    }
    out.push_str("],\"cases\":[");
    for (i, (c, r)) in cases.iter().zip(results).enumerate() {
        if i > 0 {
            out.push_str(",\n");
        }
        let _ = write!(
            out,
            "{{\"g\":{},\"t\":{},\"v\":{},\"o\":\"{}\",\"w\":{}",
            sprig::dom::json::string(&c.group),
            sprig::dom::json::string(&c.test),
            c.variant,
            r.outcome.name(),
            num(r.worst)
        );
        if !r.diagnostics.is_empty() {
            out.push_str(",\"d\":[");
            for (j, d) in r.diagnostics.iter().enumerate() {
                if j > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{}", index[d.as_str()]);
            }
            out.push(']');
        }
        if r.outcome != Outcome::Pass {
            out.push_str(",\"e\":");
            c.expected.write_json(&mut out);
            if let Some(a) = &r.actual {
                out.push_str(",\"a\":");
                a.write_json(&mut out);
            }
            if !r.note.is_empty() {
                let _ = write!(out, ",\"n\":{}", sprig::dom::json::string(&r.note));
            }
        }
        out.push('}');
    }
    let _ = write!(out, "],\n\"spec\":{spec}}}");
    out
}

#[cfg(test)]
mod tests {
    use super::{Boxes, num};

    #[test]
    fn expectations_read_back_as_written() {
        let b = Boxes::parse("0,0,400,300[20,15,360,120 0,1.5,2,3[9,9,9,9]]").unwrap();
        assert_eq!(b.rect, [0.0, 0.0, 400.0, 300.0]);
        assert_eq!(b.kids.len(), 2);
        assert_eq!(b.kids[1].rect, [0.0, 1.5, 2.0, 3.0]);
        assert_eq!(b.kids[1].kids[0].rect, [9.0; 4]);
        let mut json = String::new();
        b.write_json(&mut json);
        assert_eq!(json, "[0,0,400,300,[[20,15,360,120,[]],[0,1.5,2,3,[[9,9,9,9,[]]]]]]");
        assert!(Boxes::parse("0,0,1").is_none());
        assert!(Boxes::parse("0,0,1,1[").is_none());
    }

    #[test]
    fn numbers_are_valid_json() {
        assert_eq!(num(6.0), "6");
        assert_eq!(num(5.9996), "6");
        assert_eq!(num(36.432), "36.432");
        assert_eq!(num(25.5), "25.5");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(-3.25), "-3.25");
        assert_eq!(num(f32::INFINITY), "null");
    }

    #[test]
    fn a_different_set_of_elements_is_infinitely_different() {
        let a = Boxes::parse("0,0,10,10[0,0,1,1]").unwrap();
        let b = Boxes::parse("0,0,10,10").unwrap();
        assert!(a.worst_difference(&b).is_infinite());
        let c = Boxes::parse("0,0,10,12[0,0,1,1]").unwrap();
        assert_eq!(a.worst_difference(&c), 2.0);
    }
}

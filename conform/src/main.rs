//! `cargo run -p sprig-conform --release -- [--filter <text>] [--report <dir>] [--summary <file>] [--bless] [--fails]`
//!
//! Runs the conformance suite and prints how much of it passes, by group and by variant, with the diagnostics
//! that come with the most failures. `--report` writes `index.html` (a page to browse the results in) and
//! `results.json` to a directory, `target/conform` by default; `--bless` writes every passing case to
//! `conform/passing.txt`; `--fails` lists every case that doesn't pass; `--summary` appends the tables, in Markdown,
//! to a file (such as a CI job's summary). It exits with an error when a case in
//! `passing.txt` doesn't pass.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

use sprig_conform::{Outcome, Tally, VARIANTS};

const REPORT: &str = include_str!("../report.html");

fn main() -> ExitCode {
    let mut filter = None;
    let mut report = None;
    let mut summary = None;
    let mut bless = false;
    let mut fails = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--filter" => filter = args.next(),
            "--report" => report = args.next().map(PathBuf::from),
            "--summary" => summary = args.next().map(PathBuf::from),
            "--bless" => bless = true,
            "--fails" => fails = true,
            "-h" | "--help" => {
                println!("sprig-conform [--filter <text>] [--report <dir>] [--summary <file>] [--bless] [--fails]");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument {other:?} (try --help)");
                return ExitCode::FAILURE;
            }
        }
    }
    let home = sprig_conform::home();
    let report = report.unwrap_or_else(|| home.join("..").join("target").join("conform"));
    let run = || -> Result<_, String> {
        let mut cases = sprig_conform::load(&home)?;
        if let Some(f) = &filter {
            cases.retain(|c| c.name().contains(f.as_str()));
        }
        let font = sprig_conform::ahem(&home)?;
        let start = std::time::Instant::now();
        let results = sprig_conform::run(&home, &cases, &font)?;
        Ok((cases, results, start.elapsed()))
    };
    let (cases, results, took) = match run() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut groups: BTreeMap<&str, Tally> = BTreeMap::new();
    let mut variants = [Tally::default(); 4];
    let mut all = Tally::default();
    let mut blockers: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (c, r) in cases.iter().zip(&results) {
        groups.entry(&c.group).or_default().add(r.outcome);
        variants[c.variant].add(r.outcome);
        all.add(r.outcome);
        for d in &r.diagnostics {
            let e = blockers.entry(d).or_default();
            e.0 += 1;
            if r.outcome != Outcome::Pass {
                e.1 += 1;
            }
        }
    }
    println!(
        "{} cases in {:.1}s: {} pass ({:.1}%), {} within a pixel, {} fail, {} crash\n",
        all.cases,
        took.as_secs_f64(),
        all.pass,
        all.percent(),
        all.near,
        all.fail,
        all.crash
    );
    println!(
        "{:<16} {:>6} {:>6} {:>6} {:>6} {:>6} {:>7}",
        "", "cases", "pass", "near", "fail", "crash", "pass%"
    );
    let row = |name: &str, t: &Tally| {
        println!(
            "{:<16} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6.1}%",
            name,
            t.cases,
            t.pass,
            t.near,
            t.fail,
            t.crash,
            t.percent()
        );
    };
    for (g, t) in &groups {
        row(g, t);
    }
    println!();
    for (v, t) in VARIANTS.iter().zip(&variants) {
        row(v, t);
    }
    // Diagnostics on every case come from the shared style sheet, not the tests.
    let mut top: Vec<_> = blockers.iter().filter(|(_, (n, _))| *n < all.cases).collect();
    top.sort_by_key(|(_, (_, failing))| std::cmp::Reverse(*failing));
    if !top.is_empty() {
        println!("\nDiagnostics on the most cases that don't pass:");
        for (d, (n, failing)) in top.iter().take(12) {
            println!("  {failing:>5} of {n:>5}  {d}");
        }
    }
    if let Some(path) = &summary {
        let mut md = format!(
            "## Conformance\n\n{} of {} cases lay out as Chrome does ({:.1}%); {} within a pixel, {} crash.\n\n\
             | | cases | pass | near | fail | crash | pass% |\n|---|--:|--:|--:|--:|--:|--:|\n",
            all.pass,
            all.cases,
            all.percent(),
            all.near,
            all.crash
        );
        for (name, t) in groups
            .iter()
            .map(|(g, t)| (*g, t))
            .chain(VARIANTS.iter().copied().zip(&variants))
        {
            md += &format!(
                "| {name} | {} | {} | {} | {} | {} | {:.1}% |\n",
                t.cases,
                t.pass,
                t.near,
                t.fail,
                t.crash,
                t.percent()
            );
        }
        if !top.is_empty() {
            md += "\n| not passing | of | warning |\n|--:|--:|---|\n";
            for (d, (n, failing)) in top.iter().take(12) {
                md += &format!("| {failing} | {n} | `{}` |\n", d.replace('`', "").replace('|', r"\|"));
            }
        }
        let wrote = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, md.as_bytes()));
        if let Err(e) = wrote {
            eprintln!("can't write the summary: {e}");
        }
    }
    if fails {
        println!();
        for (c, r) in cases.iter().zip(&results) {
            if r.outcome != Outcome::Pass {
                println!("{:<5} {:>6} {}  {}", r.outcome.name(), worst(r.worst), c.name(), r.note);
            }
        }
    }

    if std::fs::create_dir_all(&report).is_ok() {
        let spec = sprig_ui::spec_json();
        let json = sprig_conform::results_json(&cases, &results, &spec, env!("CARGO_PKG_VERSION"));
        // `</` can't appear in a script element's text.
        let page = format!(
            "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n{}",
            REPORT.replace("/*RESULTS*/null", &json.replace("</", "<\\/"))
        );
        let written = std::fs::write(report.join("results.json"), &json)
            .and_then(|_| std::fs::write(report.join("index.html"), page));
        match written {
            Ok(()) => println!("\nReport: {}", report.join("index.html").display()),
            Err(e) => eprintln!("can't write the report: {e}"),
        }
    }

    if bless {
        match sprig_conform::write_passing_list(&home, &cases, &results) {
            Ok(n) => println!("Listed {n} passing cases in conform/passing.txt"),
            Err(e) => {
                eprintln!("can't write passing.txt: {e}");
                return ExitCode::FAILURE;
            }
        }
        return ExitCode::SUCCESS;
    }
    let listed = sprig_conform::passing_list(&home);
    let lost = sprig_conform::regressions(&listed, &cases, &results);
    if !lost.is_empty() {
        eprintln!("\n{} cases in passing.txt don't pass now:", lost.len());
        for n in lost.iter().take(40) {
            eprintln!("  {n}");
        }
        return ExitCode::FAILURE;
    }
    let gained = all.pass.saturating_sub(listed.len());
    if filter.is_none() && gained > 0 {
        println!("{gained} more cases pass than passing.txt lists: --bless to list them");
    }
    ExitCode::SUCCESS
}

fn worst(w: f32) -> String {
    if w.is_finite() { format!("{w:.0}px") } else { "-".into() }
}

//! Sources, spans and diagnostics.
//!
//! Every problem Sprig finds in a page (markup it can't parse, a property it doesn't support, a value it can't read)
//! is a [`Diagnostic`] pointing at the exact bytes, with a code an agent can look up and, where there is one, what to
//! write instead.

use std::fmt::Write as _;

use crate::json;

/// A byte range in a [`Source`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span {
            start: start as u32,
            end: end as u32,
        }
    }

    /// The same range moved `by` bytes later (for text embedded in another file, like a `<style>` block).
    pub fn offset(self, by: u32) -> Span {
        Span {
            start: self.start + by,
            end: self.end + by,
        }
    }
}

/// Which [`Source`] a span is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SourceId(pub u32);

/// A file Sprig read: a page, a style sheet.
#[derive(Clone, Debug)]
pub struct Source {
    pub name: String,
    pub text: String,
    line_starts: Vec<u32>,
}

impl Source {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Source {
        let text = text.into();
        let mut line_starts = vec![0];
        line_starts.extend(text.match_indices('\n').map(|(i, _)| i as u32 + 1));
        Source {
            name: name.into(),
            text,
            line_starts,
        }
    }

    /// One-based line and column (in characters) of a byte offset.
    pub fn line_col(&self, offset: u32) -> (u32, u32) {
        let offset = offset.min(self.text.len() as u32);
        let line = self.line_starts.partition_point(|&s| s <= offset) - 1;
        let start = self.line_starts[line] as usize;
        let col = self.text[start..offset as usize].chars().count();
        (line as u32 + 1, col as u32 + 1)
    }

    /// The text of a one-based line, without its line ending.
    pub fn line(&self, line: u32) -> &str {
        let i = (line as usize).saturating_sub(1).min(self.line_starts.len() - 1);
        let start = self.line_starts[i] as usize;
        let end = self.line_starts.get(i + 1).map_or(self.text.len(), |&e| e as usize);
        self.text[start..end].trim_end_matches(['\n', '\r'])
    }
}

/// The sources of a document.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    list: Vec<Source>,
}

impl Sources {
    pub fn add(&mut self, name: impl Into<String>, text: impl Into<String>) -> SourceId {
        self.list.push(Source::new(name, text));
        SourceId(self.list.len() as u32 - 1)
    }

    pub fn get(&self, id: SourceId) -> &Source {
        &self.list[id.0 as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    /// The page didn't mean what it says, or can't be read past this point.
    Error,
    /// Sprig read the page but ignored this part.
    Warning,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

/// A problem at a place in a source.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    /// Stable, kebab-case name of the kind of problem (`unknown-property`, `unclosed-element`...).
    pub code: &'static str,
    pub message: String,
    pub source: SourceId,
    pub span: Span,
    /// What to do instead, when Sprig knows.
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn error(code: &'static str, source: SourceId, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Error,
            code,
            message: message.into(),
            source,
            span,
            help: None,
        }
    }

    pub fn warning(code: &'static str, source: SourceId, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(code, source, span, message)
        }
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Diagnostic {
        self.help = Some(help.into());
        self
    }
}

/// Diagnostics as text, compiler style:
///
/// ```text
/// page.html:3:5: warning[unknown-property]: `colr` isn't a CSS property
///     3 |     colr: red;
///       |     ^^^^
///   help: did you mean `color`?
/// ```
pub fn render_text(diagnostics: &[Diagnostic], sources: &Sources) -> String {
    let mut out = String::new();
    for d in diagnostics {
        let src = sources.get(d.source);
        let (line, col) = src.line_col(d.span.start);
        let _ = writeln!(
            out,
            "{}:{line}:{col}: {}[{}]: {}",
            src.name,
            d.severity.as_str(),
            d.code,
            d.message
        );
        let text = src.line(line);
        let gutter = line.to_string().len();
        let _ = writeln!(out, "  {line:>gutter$} | {text}");
        let start_char = col as usize - 1;
        let (end_line, end_col) = src.line_col(d.span.end.max(d.span.start));
        let len = if end_line == line {
            (end_col as usize).saturating_sub(col as usize).max(1)
        } else {
            text.chars().count().saturating_sub(start_char).max(1)
        };
        let pad: String = text
            .chars()
            .take(start_char)
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let _ = writeln!(out, "  {:gutter$} | {pad}{}", "", "^".repeat(len));
        if let Some(help) = &d.help {
            let _ = writeln!(out, "  help: {help}");
        }
    }
    out
}

/// Diagnostics as a JSON array of `{severity, code, message, file, line, column, end_line, end_column, help}`.
pub fn render_json(diagnostics: &[Diagnostic], sources: &Sources) -> String {
    let mut out = String::from("[");
    for (i, d) in diagnostics.iter().enumerate() {
        let src = sources.get(d.source);
        let (line, col) = src.line_col(d.span.start);
        let (end_line, end_col) = src.line_col(d.span.end);
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "\n  {{\"severity\":{},\"code\":{},\"message\":{},\"file\":{},\"line\":{line},\"column\":{col},\
             \"end_line\":{end_line},\"end_column\":{end_col},\"help\":{}}}",
            json::string(d.severity.as_str()),
            json::string(d.code),
            json::string(&d.message),
            json::string(&src.name),
            d.help.as_deref().map_or("null".to_string(), json::string),
        );
    }
    out.push_str(if diagnostics.is_empty() { "]" } else { "\n]" });
    out
}

/// The closest of `candidates` to `word` by edit distance, if it's close enough to be a likely typo.
pub fn suggest<'a>(word: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let limit = (word.len() / 3).clamp(1, 3);
    candidates
        .into_iter()
        .map(|c| (edit_distance(word, c), c))
        .filter(|&(d, _)| d <= limit)
        .min_by_key(|&(d, _)| d)
        .map(|(_, c)| c)
}

/// Optimal string alignment distance: insertions, deletions, substitutions and swaps of neighbors (`dvi` → `div`)
/// each cost one.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let w = b.len() + 1;
    let mut d = vec![0usize; (a.len() + 1) * w];
    for i in 0..=a.len() {
        d[i * w] = i;
    }
    for (j, v) in d.iter_mut().enumerate().take(w) {
        *v = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[(i - 1) * w + j - 1] + cost)
                .min(d[(i - 1) * w + j] + 1)
                .min(d[i * w + j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[(i - 2) * w + j - 2] + 1);
            }
            d[i * w + j] = v;
        }
    }
    d[a.len() * w + b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_col_counts_from_one() {
        let s = Source::new("a", "ab\ncdé\nf");
        assert_eq!(s.line_col(0), (1, 1));
        assert_eq!(s.line_col(3), (2, 1));
        assert_eq!(s.line_col(7), (2, 4));
        assert_eq!(s.line(2), "cdé");
    }

    #[test]
    fn text_points_at_the_span() {
        let mut sources = Sources::default();
        let id = sources.add("page.css", "a {\n  colr: red;\n}");
        let d = Diagnostic::warning("unknown-property", id, Span::new(6, 10), "`colr` isn't a CSS property")
            .with_help("did you mean `color`?");
        let text = render_text(&[d], &sources);
        assert_eq!(
            text,
            "page.css:2:3: warning[unknown-property]: `colr` isn't a CSS property\n  2 |   colr: red;\n    |   ^^^^\n  help: did you mean `color`?\n"
        );
    }

    #[test]
    fn suggests_near_misses_only() {
        let props = ["color", "background-color", "border"];
        assert_eq!(suggest("colr", props), Some("color"));
        assert_eq!(suggest("backgrond-color", props), Some("background-color"));
        assert_eq!(suggest("zzz", props), None);
    }
}

//! The `css!` macro: a style sheet written as CSS in Rust, read back to its text and checked as it compiles.
//!
//! Rust splits CSS into tokens of its own (`--sp-accent` is four), so the text is put back together from where
//! each token was written: tokens that touched in the source touch in the sheet, and the rest are a space or a
//! line apart, as they were. The sheet is then parsed as Sprig parses it at run time, and whatever Sprig would
//! leave out (a property it doesn't know, a selector it refuses) is a compile error on the token it starts at.
//!
//! Some CSS doesn't lex as Rust: `2em` and `0.5ex` (a number whose `e` starts an exponent with no digits) and
//! colors like `#3ecf8e` (the same, after the `#`). Those are written with a space, `2 em` and `# "3ecf8e"`,
//! which CSS never means, and joined again. A sheet that's one string literal is taken as it is, and checked.

use proc_macro::{Delimiter, Span, TokenStream, TokenTree};
use quote::quote_spanned;
use sprig_dom::{Atoms, Diagnostic, SourceId};
use sprig_style::sheet::{Origin, parse_sheet};

pub fn expand(input: TokenStream) -> TokenStream {
    let mut sheet = Sheet::default();
    match syn::parse::<syn::LitStr>(input.clone()) {
        Ok(lit) => {
            sheet.text = lit.value();
            sheet.pieces.push((0, lit.span().unwrap()));
        }
        Err(_) => sheet.stream(input),
    }
    let mut diags = Vec::new();
    parse_sheet(
        &sheet.text,
        SourceId(0),
        0,
        Origin::Author,
        &mut Atoms::default(),
        &mut diags,
    );
    if diags.is_empty() {
        let text = &sheet.text;
        return quote_spanned!(proc_macro2::Span::call_site()=> #text).into();
    }
    let errors = diags.iter().map(|d| {
        let span = proc_macro2::Span::from(sheet.span_at(d.span.start));
        let mut message = message(d);
        if sheet.pieces.len() == 1 {
            // One string: say where in it.
            let line = sheet.text[..d.span.start as usize].matches('\n').count() + 1;
            message = format!("line {line} of the sheet: {message}");
        }
        quote_spanned!(span=> ::core::compile_error!(#message);)
    });
    quote_spanned!(proc_macro2::Span::call_site()=> { #(#errors)* "" }).into()
}

fn message(d: &Diagnostic) -> String {
    match &d.help {
        Some(help) => format!("{} ({})\nhelp: {help}", d.message, d.code),
        None => format!("{} ({})", d.message, d.code),
    }
}

/// The sheet's text as it's put back together, and where in the source each piece of it came from.
#[derive(Default)]
struct Sheet {
    text: String,
    /// Each piece's first byte in `text`, in order, and the token it was.
    pieces: Vec<(u32, Span)>,
    /// Where the last piece ended in the source.
    end: Option<Span>,
}

impl Sheet {
    fn stream(&mut self, input: TokenStream) {
        let tokens: Vec<TokenTree> = input.into_iter().collect();
        let mut i = 0;
        while i < tokens.len() {
            match &tokens[i] {
                TokenTree::Group(g) => {
                    let (open, close) = match g.delimiter() {
                        Delimiter::Parenthesis => ("(", ")"),
                        Delimiter::Brace => ("{", "}"),
                        Delimiter::Bracket => ("[", "]"),
                        Delimiter::None => ("", ""),
                    };
                    if !open.is_empty() {
                        self.piece(open, g.span_open());
                    }
                    self.stream(g.stream());
                    if !close.is_empty() {
                        self.piece(close, g.span_close());
                    }
                }
                TokenTree::Ident(id) => {
                    let text = id.to_string();
                    // `2 em`: a length Rust can't read as tokens.
                    let number = matches!(i.checked_sub(1).and_then(|j| tokens.get(j)),
                        Some(TokenTree::Literal(n)) if n.to_string().starts_with(|c: char| c.is_ascii_digit()));
                    if number && matches!(text.as_str(), "em" | "ex") {
                        self.glue(&text, id.span());
                    } else {
                        self.piece(&text, id.span());
                    }
                }
                TokenTree::Punct(p) => {
                    // `# "3ecf8e"`: a color Rust can't read as tokens (a digit, then an `e` that isn't an exponent).
                    // The space is Rust 2024's, which keeps `#"..."` for itself; CSS has no `#` before a string.
                    if let (Some(TokenTree::Literal(lit)), '#') = (tokens.get(i + 1), p.as_char()) {
                        let s = lit.to_string();
                        if let Some(hex) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                            self.piece("#", p.span());
                            self.glue(hex, lit.span());
                            i += 2;
                            continue;
                        }
                    }
                    self.piece(&p.as_char().to_string(), p.span());
                }
                TokenTree::Literal(lit) => {
                    let text = lit.span().source_text().unwrap_or_else(|| lit.to_string());
                    self.piece(&text, lit.span());
                }
            }
            i += 1;
        }
    }

    /// Adds a token's text: right after the last one if they touched in the source, else after a space, or a line
    /// break if it was on a later line.
    fn piece(&mut self, text: &str, span: Span) {
        if let Some(end) = self.end {
            if span.start().line() > end.line() {
                self.text.push('\n');
            } else if !touch(end, span) {
                self.text.push(' ');
            }
        }
        self.pieces.push((self.text.len() as u32, span));
        self.text.push_str(text);
        self.end = Some(span.end());
    }

    /// Adds a token's text right after the last one's, wherever it was written.
    fn glue(&mut self, text: &str, span: Span) {
        self.pieces.push((self.text.len() as u32, span));
        self.text.push_str(text);
        self.end = Some(span.end());
    }

    /// The token the byte at `at` of the text came from.
    fn span_at(&self, at: u32) -> Span {
        let i = self.pieces.partition_point(|&(start, _)| start <= at);
        self.pieces
            .get(i.saturating_sub(1))
            .map_or_else(Span::call_site, |&(_, span)| span)
    }
}

/// Whether `b` starts where `a` ends.
fn touch(a: Span, b: Span) -> bool {
    let (a, b) = (a.end(), b.start());
    a.line() == b.line() && a.column() == b.column()
}

//! Style sheets: rules of selectors and declarations, parsed once, with a diagnostic for everything left out.

use std::sync::Arc;

use sprig_dom::{Atoms, Diagnostic, SourceId, Span};

use crate::animation::{Keyframe, Keyframes};
use crate::props::{self, Decl, DeclError};
use crate::selector::{self, Selector};
use crate::token::{Tok, Token, lowercase, reuse_tokens, spare_tokens, tokenize, tokenize_into};

/// Where a sheet comes from; author sheets win over the user-agent sheet whatever the specificity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    UserAgent,
    Author,
}

/// A declaration and where it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub decl: Decl,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct StyleSheet {
    pub origin: Origin,
    pub source: SourceId,
    pub rules: Vec<Rule>,
    /// Its `@keyframes` rules, in order (a later one of a name wins).
    pub keyframes: Vec<Keyframes>,
}

/// Parses a sheet. `base` is the byte offset of `text` in its source (for a `<style>` block inside a page).
pub fn parse_sheet(
    text: &str,
    source: SourceId,
    base: u32,
    origin: Origin,
    atoms: &mut Atoms,
    diags: &mut Vec<Diagnostic>,
) -> StyleSheet {
    let toks = tokenize(text);
    let mut rules = Vec::new();
    let mut keyframes = Vec::new();
    let mut i = 0;
    let at = |span: Span| span.offset(base);
    while i < toks.len() {
        match toks[i].tok {
            Tok::Whitespace | Tok::Semicolon => {
                i += 1;
            }
            Tok::AtKeyword(name) => {
                let span = toks[i].span;
                let end = skip_statement(&toks, i);
                let lower = lowercase(name);
                if lower == "keyframes" {
                    if let Some(k) = parse_keyframes(text, &toks[i + 1..end], source, base, span, diags) {
                        keyframes.push(k);
                    }
                    i = end;
                    continue;
                }
                let (code, help) = match lower.as_str() {
                    "media" | "container" => (
                        "planned-at-rule",
                        "width queries are planned; until then style one size",
                    ),
                    "import" => (
                        "unsupported-at-rule",
                        "load sheets with <link rel=\"stylesheet\" href=\"...\"> instead",
                    ),
                    "font-face" => (
                        "planned-at-rule",
                        "register fonts with the host API (`Document::add_font`) for now",
                    ),
                    _ => ("unsupported-at-rule", "Sprig's style sheets hold style rules only"),
                };
                diags.push(
                    Diagnostic::warning(
                        code,
                        source,
                        at(span),
                        format!("`@{name}` isn't supported; its rules are ignored"),
                    )
                    .with_help(help),
                );
                i = end;
            }
            Tok::RBrace => {
                diags.push(
                    Diagnostic::error("stray-brace", source, at(toks[i].span), "`}` without a matching `{`")
                        .with_help("remove it"),
                );
                i += 1;
            }
            _ => {
                let start = i;
                let Some(open) = (i..toks.len()).find(|&k| toks[k].tok == Tok::LBrace) else {
                    diags.push(Diagnostic::error(
                        "expected-block",
                        source,
                        at(toks[i].span),
                        "selector without a `{ ... }` block",
                    ));
                    break;
                };
                let close = matching_brace(&toks, open);
                let span = Span {
                    start: toks[start].span.start,
                    end: toks.get(close).map_or(text.len() as u32, |t| t.span.end),
                };
                if close >= toks.len() {
                    diags.push(
                        Diagnostic::error("unclosed-block", source, at(toks[open].span), "`{` is never closed")
                            .with_help("add `}` where the rule ends"),
                    );
                }
                let body = &toks[open + 1..close.min(toks.len())];
                let mut selector_warnings = Vec::new();
                match selector::parse_list_reported(&toks[start..open], atoms, &mut selector_warnings) {
                    Ok(selectors) => {
                        let declarations = parse_block(text, body, source, base, diags);
                        rules.push(Rule {
                            selectors,
                            declarations,
                            span: at(span),
                        });
                    }
                    Err(e) => {
                        let espan = if e.span == Span::default() {
                            toks[start].span
                        } else {
                            e.span
                        };
                        let mut d = Diagnostic::error(
                            "unsupported-selector",
                            source,
                            at(espan),
                            format!("{}; the rule is ignored", e.message),
                        );
                        d.help = e.help;
                        diags.push(d);
                    }
                }
                for e in selector_warnings {
                    let mut d = Diagnostic::error(
                        "discarded-selector",
                        source,
                        at(e.span),
                        format!("{}; this branch of :is() or :where() is ignored", e.message),
                    );
                    d.help = e.help;
                    diags.push(d);
                }
                i = close + 1;
            }
        }
    }
    StyleSheet {
        origin,
        source,
        rules,
        keyframes,
    }
}

/// A `@keyframes` rule from the tokens after its at-keyword: its name, then a block of keyframes, each a list of
/// offsets (`from`, `to`, percentages) and declarations. A declaration of a property Sprig doesn't animate is
/// reported and left out.
fn parse_keyframes(
    text: &str,
    toks: &[Token<'_>],
    source: SourceId,
    base: u32,
    span: Span,
    diags: &mut Vec<Diagnostic>,
) -> Option<Keyframes> {
    let at = |s: Span| s.offset(base);
    let mut k = 0;
    while toks.get(k).is_some_and(|t| t.tok == Tok::Whitespace) {
        k += 1;
    }
    let name = match toks.get(k).map(|t| t.tok) {
        Some(Tok::Ident(n))
            if !matches!(
                lowercase(n).as_str(),
                "none" | "initial" | "inherit" | "unset" | "default"
            ) =>
        {
            n
        }
        Some(Tok::Str(n)) => n,
        _ => {
            diags.push(
                Diagnostic::error("expected-keyframes-name", source, at(span), "`@keyframes` needs a name")
                    .with_help("write `@keyframes name { from { ... } to { ... } }`"),
            );
            return None;
        }
    };
    let open = (k..toks.len()).find(|&j| toks[j].tok == Tok::LBrace)?;
    let close = matching_brace(toks, open);
    let body = &toks[open + 1..close.min(toks.len())];
    let mut frames = Vec::new();
    let mut j = 0;
    while j < body.len() {
        if matches!(body[j].tok, Tok::Whitespace | Tok::Semicolon) {
            j += 1;
            continue;
        }
        let Some(lb) = (j..body.len()).find(|&q| body[q].tok == Tok::LBrace) else {
            diags.push(Diagnostic::error(
                "expected-block",
                source,
                at(body[j].span),
                "keyframe without a `{ ... }` block",
            ));
            break;
        };
        let rb = matching_brace(body, lb);
        let selector_span = Span {
            start: body[j].span.start,
            end: body[lb].span.start,
        };
        let mut offsets = Vec::new();
        let mut bad = false;
        for t in &body[j..lb] {
            match t.tok {
                Tok::Whitespace | Tok::Comma => {}
                Tok::Ident(s) if s.eq_ignore_ascii_case("from") => offsets.push(0.0),
                Tok::Ident(s) if s.eq_ignore_ascii_case("to") => offsets.push(1.0),
                Tok::Percentage(p) if (0.0..=100.0).contains(&p) => offsets.push(p / 100.0),
                _ => bad = true,
            }
        }
        let decls = parse_block(text, &body[lb + 1..rb.min(body.len())], source, base, diags);
        j = rb + 1;
        if bad || offsets.is_empty() {
            diags.push(
                Diagnostic::error(
                    "bad-keyframe-selector",
                    source,
                    at(selector_span),
                    "a keyframe is `from`, `to` or a percentage from 0% to 100%; this one is ignored",
                )
                .with_help("write `from`, `to` or `50%`, several separated by commas"),
            );
            continue;
        }
        let mut easing = None;
        let mut kept = Vec::with_capacity(decls.len());
        for d in decls {
            match &d.decl {
                Decl::AnimationTimingFunction(e) => easing = e.first().copied(),
                decl if crate::transition::Animatable::of_decl(decl).is_some() => kept.push(d),
                _ => {
                    let written = &text[(d.span.start - base) as usize..(d.span.end - base) as usize];
                    let name = written.split(':').next().unwrap_or(written).trim();
                    diags.push(
                        Diagnostic::warning(
                            "not-animated",
                            source,
                            d.span,
                            format!("`{name}` doesn't animate in Sprig; a keyframe can't set it"),
                        )
                        .with_help(ANIMATED),
                    );
                }
            }
        }
        let declarations: Arc<[_]> = kept.into();
        for offset in offsets {
            frames.push(Keyframe {
                offset,
                declarations: declarations.clone(),
                easing,
            });
        }
    }
    Some(Keyframes {
        name: Arc::from(name),
        frames,
    })
}

/// What Sprig animates, for a diagnostic's help.
pub(crate) const ANIMATED: &str = "Sprig animates color, background-color, border-color, opacity and transform";

/// Parses a `style` attribute's declarations; `base` is the offset of the value in the page.
pub fn parse_inline(text: &str, source: SourceId, base: u32, diags: &mut Vec<Diagnostic>) -> Vec<Declaration> {
    let mut out = Vec::new();
    parse_inline_into(text, source, base, diags, &mut InlineScratch::default(), &mut out);
    out
}

/// The lists [`parse_inline_into`] keeps between calls, so that parsing allocates only what the declarations
/// keep once they've grown.
#[derive(Clone, Debug, Default)]
pub struct InlineScratch {
    toks: Vec<Token<'static>>,
    decls: Vec<Decl>,
}

/// [`parse_inline`], appending to `out`.
pub fn parse_inline_into(
    text: &str,
    source: SourceId,
    base: u32,
    diags: &mut Vec<Diagnostic>,
    scratch: &mut InlineScratch,
    out: &mut Vec<Declaration>,
) {
    let mut toks = reuse_tokens(&mut scratch.toks);
    tokenize_into(text, &mut toks);
    parse_block_into(text, &toks, source, base, diags, &mut scratch.decls, out);
    scratch.toks = spare_tokens(toks);
}

fn matching_brace(toks: &[Token<'_>], open: usize) -> usize {
    let mut depth = 0;
    for (k, t) in toks.iter().enumerate().skip(open) {
        match t.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// The index after an at-rule: past its `;` or its block.
fn skip_statement(toks: &[Token<'_>], start: usize) -> usize {
    for k in start..toks.len() {
        match toks[k].tok {
            Tok::Semicolon => return k + 1,
            Tok::LBrace => return matching_brace(toks, k) + 1,
            _ => {}
        }
    }
    toks.len()
}

fn parse_block(
    text: &str,
    toks: &[Token<'_>],
    source: SourceId,
    base: u32,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Declaration> {
    let mut out = Vec::new();
    parse_block_into(text, toks, source, base, diags, &mut Vec::new(), &mut out);
    out
}

/// [`parse_block`], appending to `out`, with `decls` for each declaration's.
fn parse_block_into(
    text: &str,
    toks: &[Token<'_>],
    source: SourceId,
    base: u32,
    diags: &mut Vec<Diagnostic>,
    decls: &mut Vec<Decl>,
    out: &mut Vec<Declaration>,
) {
    let mut i = 0;
    while i < toks.len() {
        // One declaration: up to the next top-level `;`.
        let mut depth = 0i32;
        let mut end = i;
        while end < toks.len() {
            match toks[end].tok {
                Tok::LParen | Tok::Function(_) | Tok::LBrace | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBrace | Tok::RBracket => depth -= 1,
                Tok::Semicolon if depth <= 0 => break,
                _ => {}
            }
            end += 1;
        }
        declaration(text, &toks[i..end], source, base, diags, decls, out);
        i = end + 1;
    }
}

fn declaration(
    text: &str,
    toks: &[Token<'_>],
    source: SourceId,
    base: u32,
    diags: &mut Vec<Diagnostic>,
    decls: &mut Vec<Decl>,
    out: &mut Vec<Declaration>,
) {
    decls.clear();
    let toks = {
        let mut t = toks;
        while t.first().is_some_and(|t| t.tok == Tok::Whitespace) {
            t = &t[1..];
        }
        while t.last().is_some_and(|t| t.tok == Tok::Whitespace) {
            t = &t[..t.len() - 1];
        }
        t
    };
    let Some(first) = toks.first() else { return };
    let decl_span = Span {
        start: first.span.start,
        end: toks.last().unwrap().span.end,
    };
    let at = |s: Span| s.offset(base);
    let Tok::Ident(raw_name) = first.tok else {
        diags.push(
            Diagnostic::error(
                "expected-declaration",
                source,
                at(decl_span),
                "expected `property: value`",
            )
            .with_help("declarations are separated by `;`"),
        );
        return;
    };
    let name_span = first.span;
    let mut k = 1;
    while toks.get(k).is_some_and(|t| t.tok == Tok::Whitespace) {
        k += 1;
    }
    if toks.get(k).map(|t| t.tok) != Some(Tok::Colon) {
        diags.push(
            Diagnostic::error(
                "expected-colon",
                source,
                at(decl_span),
                format!("`{raw_name}` must be followed by `:`"),
            )
            .with_help(format!("write `{raw_name}: value;`")),
        );
        return;
    }
    let mut value = &toks[k + 1..];
    while value.first().is_some_and(|t| t.tok == Tok::Whitespace) {
        value = &value[1..];
    }
    // `!important` is read and ignored, with a warning.
    let n = value.len();
    if n >= 2
        && value[n - 2].tok == Tok::Delim('!')
        && matches!(value[n - 1].tok, Tok::Ident(s) if s.eq_ignore_ascii_case("important"))
    {
        diags.push(
            Diagnostic::warning(
                "unsupported-important",
                source,
                at(Span {
                    start: value[n - 2].span.start,
                    end: value[n - 1].span.end,
                }),
                "`!important` isn't supported and is ignored",
            )
            .with_help("raise the selector's specificity instead"),
        );
        value = &value[..n - 2];
        while value.last().is_some_and(|t| t.tok == Tok::Whitespace) {
            value = &value[..value.len() - 1];
        }
    }
    let raw_value = match (value.first(), value.last()) {
        (Some(a), Some(b)) => &text[a.span.start as usize..b.span.end as usize],
        _ => "",
    };
    if raw_name.starts_with("--") {
        out.push(Declaration {
            decl: match props::CssWide::parse(value) {
                Some(keyword) => Decl::CustomWide(Arc::from(raw_name), keyword),
                None => Decl::Custom(Arc::from(raw_name), Arc::from(raw_value.trim())),
            },
            span: at(decl_span),
        });
        return;
    }
    let name = lowercase(raw_name);
    if value.is_empty() {
        diags.push(Diagnostic::error(
            "empty-value",
            source,
            at(decl_span),
            format!("`{name}` has no value"),
        ));
        return;
    }
    let uses_var = value
        .iter()
        .any(|t| matches!(t.tok, Tok::Function(f) if f.eq_ignore_ascii_case("var")));
    let result = if uses_var {
        props::lookup(&name).map(|spec| {
            decls.push(Decl::Pending {
                name: spec.name,
                value: Arc::from(raw_value),
            })
        })
    } else {
        props::parse_onto(&name, value, decls)
    };
    // A transition of a property Sprig doesn't animate is kept (the others in its list still run) and reported:
    // the property changes at once.
    for d in decls.iter() {
        if let Decl::TransitionProperty(list) = d {
            for p in list.iter() {
                if let crate::transition::TransitionProperty::Other(n) = p {
                    let value_span = Span {
                        start: value[0].span.start,
                        end: value.last().unwrap().span.end,
                    };
                    diags.push(
                        Diagnostic::warning(
                            "not-animated",
                            source,
                            at(value_span),
                            format!("`{n}` doesn't transition in Sprig; it changes at once"),
                        )
                        .with_help(ANIMATED),
                    );
                }
            }
        }
    }
    match result {
        Ok(()) => out.extend(decls.drain(..).map(|decl| Declaration {
            decl,
            span: at(decl_span),
        })),
        Err(e) => {
            let value_span = Span {
                start: value[0].span.start,
                end: value.last().unwrap().span.end,
            };
            diags.push(decl_error(&name, raw_value, e, source, at(name_span), at(value_span)));
        }
    }
}

/// The diagnostic for a declaration Sprig can't use.
pub fn decl_error(
    name: &str,
    value: &str,
    e: DeclError,
    source: SourceId,
    name_span: Span,
    value_span: Span,
) -> Diagnostic {
    match e {
        DeclError::Unknown { suggestion } => Diagnostic::error(
            "unknown-property",
            source,
            name_span,
            format!("`{name}` isn't a property Sprig knows"),
        )
        .with_help(match suggestion {
            Some(s) => format!("did you mean `{s}`?"),
            None => "`sprig spec` lists the supported properties".into(),
        }),
        DeclError::Unsupported { reason } => Diagnostic::warning(
            "unsupported-property",
            source,
            name_span,
            format!("`{name}` isn't supported and is ignored"),
        )
        .with_help(reason),
        DeclError::Planned { milestone } => Diagnostic::warning(
            "planned-property",
            source,
            name_span,
            format!("`{name}` is planned for {milestone} and ignored until then"),
        ),
        DeclError::Invalid { syntax } => Diagnostic::error(
            "invalid-value",
            source,
            value_span,
            format!("`{value}` isn't a valid value for `{name}`"),
        )
        .with_help(format!("`{name}` takes {syntax}")),
        DeclError::UnsupportedValue { reason } => Diagnostic::warning(
            "unsupported-value",
            source,
            value_span,
            format!("`{name}: {value}` isn't supported and is ignored"),
        )
        .with_help(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{ColorValue, Length};

    fn sheet(css: &str) -> (StyleSheet, Vec<Diagnostic>) {
        let mut atoms = Atoms::default();
        let mut diags = Vec::new();
        let s = parse_sheet(css, SourceId(0), 0, Origin::Author, &mut atoms, &mut diags);
        (s, diags)
    }

    fn codes(d: &[Diagnostic]) -> Vec<&'static str> {
        d.iter().map(|d| d.code).collect()
    }

    #[test]
    fn parses_rules_and_declarations() {
        let (s, d) = sheet(":root { --accent: #f00 } .a, b > i { color: red; padding: 1px 2px; color: var(--accent) }");
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(s.rules.len(), 2);
        let r = &s.rules[1];
        assert_eq!(r.selectors.len(), 2);
        assert_eq!(r.declarations.len(), 6);
        assert!(matches!(&r.declarations[0].decl, Decl::Color(ColorValue::Color(_))));
        assert!(matches!(&r.declarations[5].decl, Decl::Pending { name: "color", .. }));
        assert!(matches!(&s.rules[0].declarations[0].decl, Decl::Custom(n, v) if &**n == "--accent" && &**v == "#f00"));
    }

    #[test]
    fn keeps_going_past_mistakes() {
        let css = "@media (x) { a { color: red } }\na { colr: red; width: banana; table-layout: fixed; color: blue !important }\np + q { color: red }\nb { margin: 0 }";
        let (s, d) = sheet(css);
        assert_eq!(
            codes(&d),
            [
                "planned-at-rule",
                "unknown-property",
                "invalid-value",
                "unsupported-property",
                "unsupported-important",
                "unsupported-selector"
            ]
        );
        assert_eq!(s.rules.len(), 2);
        assert_eq!(s.rules[0].declarations.len(), 1);
        assert_eq!(s.rules[1].declarations.len(), 4);
        // The invalid value's span covers the value.
        let inv = &d[2];
        assert_eq!(&css[inv.span.start as usize..inv.span.end as usize], "banana");
    }

    #[test]
    fn inline_style_spans_point_into_the_page() {
        let mut diags = Vec::new();
        let decls = parse_inline("width: 10px; heigth: 2px", SourceId(0), 100, &mut diags);
        assert_eq!(
            decls[0].decl,
            Decl::Width(crate::values::Size::Length(Length::Px(10.0)))
        );
        assert_eq!(diags[0].span, Span::new(113, 119));
    }
}

//! A CSS tokenizer: the subset of CSS Syntax Level 3 that Sprig's grammar needs, with byte spans.

use sprig_dom::Span;

/// A word in ASCII lowercase, for comparing against keywords: borrowed when it already is, and only allocated when
/// it's longer than any keyword.
pub enum Lower<'s> {
    Same(&'s str),
    Short([u8; 32], u8),
    Long(String),
}

/// `s` in ASCII lowercase, without allocating for a word that's already lowercase or as short as a keyword.
pub fn lowercase(s: &str) -> Lower<'_> {
    if !s.bytes().any(|b| b.is_ascii_uppercase()) {
        return Lower::Same(s);
    }
    if s.len() <= 32 {
        let mut buf = [0u8; 32];
        for (to, b) in buf.iter_mut().zip(s.bytes()) {
            *to = b.to_ascii_lowercase();
        }
        return Lower::Short(buf, s.len() as u8);
    }
    Lower::Long(s.to_ascii_lowercase())
}

impl Lower<'_> {
    pub fn as_str(&self) -> &str {
        match self {
            Lower::Same(s) => s,
            // ASCII lowercase keeps UTF-8 valid.
            Lower::Short(buf, n) => std::str::from_utf8(&buf[..*n as usize]).unwrap_or_default(),
            Lower::Long(s) => s,
        }
    }
}

impl std::ops::Deref for Lower<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<str> for Lower<'_> {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Lower<'_> {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl std::fmt::Display for Lower<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tok<'a> {
    Ident(&'a str),
    /// A name followed by `(`; the arguments are the tokens up to the matching [`Tok::RParen`].
    Function(&'a str),
    AtKeyword(&'a str),
    /// `#` and the name after it.
    Hash(&'a str),
    Str(&'a str),
    /// An unquoted `url(...)`: what's between its parentheses, without the whitespace around it. A quoted one is
    /// a [`Tok::Function`] with a [`Tok::Str`] argument.
    Url(&'a str),
    Number(f32),
    Percentage(f32),
    Dimension(f32, &'a str),
    Whitespace,
    Colon,
    Semicolon,
    Comma,
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Delim(char),
    /// A string without its closing quote.
    BadString,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Token<'a> {
    pub tok: Tok<'a>,
    pub span: Span,
}

/// The unquoted `url(` whose body starts at `from` (just past the parenthesis): its token and where the token
/// ends, past the `)`. `None` when the body is quoted, which is a function and a string. One with a quote, a
/// parenthesis or whitespace inside, or no `)`, is a bad string.
fn unquoted_url(text: &str, from: usize) -> Option<(Tok<'_>, usize)> {
    let b = text.as_bytes();
    if b.get(from - 1) != Some(&b'(') {
        return None;
    }
    let body = from + b[from..].iter().take_while(|c| c.is_ascii_whitespace()).count();
    if matches!(b.get(body), Some(b'"' | b'\'')) {
        return None;
    }
    let mut j = body;
    while j < b.len() && !matches!(b[j], b')' | b'"' | b'\'' | b'(') && !b[j].is_ascii_whitespace() {
        j += if b[j] == b'\\' { 2 } else { 1 };
    }
    let j = j.min(b.len());
    let close = j + b[j..].iter().take_while(|c| c.is_ascii_whitespace()).count();
    if b.get(close) == Some(&b')') {
        Some((Tok::Url(&text[body..j]), close + 1))
    } else {
        // Up to the `)`, or the end, so what follows tokenizes as it would after a whole url.
        let end = b[j..].iter().position(|&c| c == b')').map_or(b.len(), |k| j + k + 1);
        Some((Tok::BadString, end))
    }
}

/// A string token's text with its escapes read: a backslash and up to six hex digits (and one whitespace after
/// them) is that code point, a backslash before a newline is nothing, and before anything else is that character.
pub fn unescape(s: &str) -> String {
    if !s.contains('\\') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let mut hex = String::new();
        while hex.len() < 6
            && let Some(&h) = chars.peek().filter(|h| h.is_ascii_hexdigit())
        {
            hex.push(h);
            chars.next();
        }
        if hex.is_empty() {
            match chars.next() {
                Some('\n') | None => {}
                Some(c) => out.push(c),
            }
            continue;
        }
        chars.next_if(|w| w.is_ascii_whitespace());
        let code = u32::from_str_radix(&hex, 16).unwrap_or(0xfffd);
        out.push(char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{fffd}'));
    }
    out
}

/// Tokens of `text`, comments dropped. Spans are relative to `text`.
pub fn tokenize(text: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    tokenize_into(text, &mut out);
    out
}

/// An empty token list with `spare`'s memory, for text of any lifetime; [`spare_tokens`] gives the memory back.
pub fn reuse_tokens<'a>(spare: &mut Vec<Token<'static>>) -> Vec<Token<'a>> {
    let mut v = std::mem::take(spare);
    v.clear();
    // Collecting an empty list's iterator into one of the same layout keeps its memory.
    v.into_iter().map(|_| unreachable!("the list is empty")).collect()
}

/// A token list's memory, emptied, for [`reuse_tokens`].
pub fn spare_tokens(mut v: Vec<Token<'_>>) -> Vec<Token<'static>> {
    v.clear();
    v.into_iter().map(|_| unreachable!("the list is empty")).collect()
}

/// [`tokenize`], appending to `out`.
pub fn tokenize_into<'a>(text: &'a str, out: &mut Vec<Token<'a>>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        let c = b[i];
        let tok = match c {
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = text[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
                continue;
            }
            c if c.is_ascii_whitespace() => {
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                Tok::Whitespace
            }
            b'"' | b'\'' => {
                let body = i + 1;
                let mut j = body;
                while j < b.len() && b[j] != c && b[j] != b'\n' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let j = j.min(b.len());
                if j < b.len() && b[j] == c {
                    i = j + 1;
                    Tok::Str(&text[body..j])
                } else {
                    i = j;
                    Tok::BadString
                }
            }
            b'#' if b.get(i + 1).is_some_and(|&n| is_name(n)) => {
                i = name_end(b, i + 1);
                Tok::Hash(&text[start + 1..i])
            }
            b'@' if starts_ident(&b[i + 1..]) => {
                i = name_end(b, i + 1);
                Tok::AtKeyword(&text[start + 1..i])
            }
            _ if starts_number(&b[i..]) => {
                i = number_end(b, i);
                let value: f32 = text[start..i].parse().unwrap_or(0.0);
                if b.get(i) == Some(&b'%') {
                    i += 1;
                    Tok::Percentage(value)
                } else if starts_ident(&b[i..]) {
                    let u = i;
                    i = name_end(b, i);
                    Tok::Dimension(value, &text[u..i])
                } else {
                    Tok::Number(value)
                }
            }
            _ if starts_ident(&b[i..]) => {
                i = name_end(b, i);
                let url = text[start..i].eq_ignore_ascii_case("url");
                if url && let Some((tok, end)) = unquoted_url(text, i + 1) {
                    i = end;
                    tok
                } else if b.get(i) == Some(&b'(') {
                    i += 1;
                    Tok::Function(&text[start..i - 1])
                } else {
                    Tok::Ident(&text[start..i])
                }
            }
            _ => {
                let ch = text[i..].chars().next().unwrap();
                i += ch.len_utf8();
                match ch {
                    ':' => Tok::Colon,
                    ';' => Tok::Semicolon,
                    ',' => Tok::Comma,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '[' => Tok::LBracket,
                    ']' => Tok::RBracket,
                    c => Tok::Delim(c),
                }
            }
        };
        out.push(Token {
            tok,
            span: Span::new(start, i),
        });
    }
}

fn is_name(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 0x80
}

fn starts_ident(b: &[u8]) -> bool {
    match b {
        [b'-', b'-', ..] => true,
        [b'-', c, ..] => c.is_ascii_alphabetic() || *c == b'_' || *c >= 0x80,
        [c, ..] => c.is_ascii_alphabetic() || *c == b'_' || *c >= 0x80,
        [] => false,
    }
}

fn name_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && is_name(b[i]) {
        i += 1;
    }
    i
}

fn starts_number(b: &[u8]) -> bool {
    let b = match b {
        [b'+' | b'-', rest @ ..] => rest,
        _ => b,
    };
    match b {
        [c, ..] if c.is_ascii_digit() => true,
        [b'.', c, ..] => c.is_ascii_digit(),
        _ => false,
    }
}

fn number_end(b: &[u8], mut i: usize) -> usize {
    if matches!(b[i], b'+' | b'-') {
        i += 1;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && matches!(b[j], b'+' | b'-') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            i = j;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok<'_>> {
        tokenize(s).into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn tokenizes_a_rule() {
        assert_eq!(
            toks("a.b > #c{margin:-1.5em 10%/*x*/;--x:rgb(1 2 3)}"),
            [
                Tok::Ident("a"),
                Tok::Delim('.'),
                Tok::Ident("b"),
                Tok::Whitespace,
                Tok::Delim('>'),
                Tok::Whitespace,
                Tok::Hash("c"),
                Tok::LBrace,
                Tok::Ident("margin"),
                Tok::Colon,
                Tok::Dimension(-1.5, "em"),
                Tok::Whitespace,
                Tok::Percentage(10.0),
                Tok::Semicolon,
                Tok::Ident("--x"),
                Tok::Colon,
                Tok::Function("rgb"),
                Tok::Number(1.0),
                Tok::Whitespace,
                Tok::Number(2.0),
                Tok::Whitespace,
                Tok::Number(3.0),
                Tok::RParen,
                Tok::RBrace,
            ]
        );
    }

    #[test]
    fn numbers_and_strings() {
        assert_eq!(
            toks(".5px 1e2 +3"),
            [
                Tok::Dimension(0.5, "px"),
                Tok::Whitespace,
                Tok::Number(100.0),
                Tok::Whitespace,
                Tok::Number(3.0)
            ]
        );
        assert_eq!(toks("'a b' \"c"), [Tok::Str("a b"), Tok::Whitespace, Tok::BadString]);
        assert_eq!(toks("url( a/b.png )"), [Tok::Url("a/b.png")]);
        assert_eq!(
            toks("URL(#x) red"),
            [Tok::Url("#x"), Tok::Whitespace, Tok::Ident("red")]
        );
        assert_eq!(
            toks("url(\"a b.png\")"),
            [Tok::Function("url"), Tok::Str("a b.png"), Tok::RParen]
        );
        assert_eq!(
            toks("url(a b) red"),
            [Tok::BadString, Tok::Whitespace, Tok::Ident("red")]
        );
        assert_eq!(toks("url(a"), [Tok::BadString]);
        assert_eq!(toks("url()"), [Tok::Url("")]);
        assert_eq!(
            toks("-x @media"),
            [Tok::Ident("-x"), Tok::Whitespace, Tok::AtKeyword("media")]
        );
    }
}

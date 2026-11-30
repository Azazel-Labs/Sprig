//! A CSS tokenizer: the subset of CSS Syntax Level 3 that Sprig's grammar needs, with byte spans.

use sprig_dom::Span;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tok<'a> {
    Ident(&'a str),
    /// A name followed by `(`; the arguments are the tokens up to the matching [`Tok::RParen`].
    Function(&'a str),
    AtKeyword(&'a str),
    /// `#` and the name after it.
    Hash(&'a str),
    Str(&'a str),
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

/// Tokens of `text`, comments dropped. Spans are relative to `text`.
pub fn tokenize(text: &str) -> Vec<Token<'_>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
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
                if b.get(i) == Some(&b'(') {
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
    out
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
        assert_eq!(
            toks("-x @media"),
            [Tok::Ident("-x"), Tok::Whitespace, Tok::AtKeyword("media")]
        );
    }
}

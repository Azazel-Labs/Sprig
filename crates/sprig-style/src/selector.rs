//! Selectors: compounds of type, class, id, attribute and pseudo-class tests joined by descendant and child
//! combinators. Sibling combinators are left out on purpose: they make one change restyle arbitrarily many nodes
//! across the tree. The structural pseudo-classes (`:first-child`, `:nth-child(2n+1)`, `:last-of-type` and the
//! rest) are in: adding or removing a child restyles its parent's subtree, and only when a rule uses one.

use std::cell::RefCell;

use sprig_dom::{Atom, Atoms, ElementState, NodeId, NodeKind, Span, Tree, USERS};

use crate::token::{Tok, Token, lowercase};

mod logical;
pub use logical::Logical;
pub(crate) use logical::SubjectKey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    Descendant,
    Child,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttrOp {
    Exists,
    Equals(String),
    /// `~=`: one of the space-separated words.
    Includes(String),
    /// `|=`: equal, or followed by `-`.
    DashMatch(String),
    Prefix(String),
    Suffix(String),
    Substring(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttrSel {
    pub name: Atom,
    pub op: AttrOp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pseudo {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    /// One of the states users have, for the users in the mask (a bit each): `:hover-by(n)` and the like.
    By(ElementState, u8),
    Disabled,
    Enabled,
    /// A checkbox or radio button that's checked, or a select's chosen option.
    Checked,
    /// A select whose options are open.
    Open,
    PlaceholderShown,
    /// Being dragged.
    Dragging,
    /// A drop target that takes the drag going on: `:drop`, or `:drop(valid)`.
    Drop,
    /// The drop target the drag going on would land on now: `:drop(active)`.
    DropActive,
    FirstChild,
    LastChild,
    OnlyChild,
    /// `:nth-child(an+b)` and its kin: the element is at a position `a*n + b` for some `n` of 0 or more, counting
    /// its element siblings from 1, from the last when `last`, and only those of its own type when `of_type`.
    /// `:first-of-type` and `:last-of-type` are `0n+1` of their type.
    Nth {
        a: i32,
        b: i32,
        last: bool,
        of_type: bool,
    },
    OnlyOfType,
    Root,
}

const PSEUDOS: &[(&str, Pseudo)] = &[
    ("hover", Pseudo::Hover),
    ("active", Pseudo::Active),
    ("focus", Pseudo::Focus),
    ("focus-visible", Pseudo::FocusVisible),
    ("focus-within", Pseudo::FocusWithin),
    ("disabled", Pseudo::Disabled),
    ("enabled", Pseudo::Enabled),
    ("checked", Pseudo::Checked),
    ("open", Pseudo::Open),
    ("placeholder-shown", Pseudo::PlaceholderShown),
    ("dragging", Pseudo::Dragging),
    ("drop", Pseudo::Drop),
    ("first-child", Pseudo::FirstChild),
    ("last-child", Pseudo::LastChild),
    ("only-child", Pseudo::OnlyChild),
    (
        "first-of-type",
        Pseudo::Nth {
            a: 0,
            b: 1,
            last: false,
            of_type: true,
        },
    ),
    (
        "last-of-type",
        Pseudo::Nth {
            a: 0,
            b: 1,
            last: true,
            of_type: true,
        },
    ),
    ("only-of-type", Pseudo::OnlyOfType),
    ("root", Pseudo::Root),
];

/// The structural pseudo-classes that take an `an+b`, with whether they count from the last and only the
/// element's own type.
const PSEUDOS_NTH: &[(&str, bool, bool)] = &[
    ("nth-child", false, false),
    ("nth-last-child", true, false),
    ("nth-of-type", false, true),
    ("nth-last-of-type", true, true),
];

/// The pseudo-classes that take a user, `:hover-by(n)` for user `n` from 1: what the plain one is for one user.
const PSEUDOS_BY: &[(&str, ElementState)] = &[
    ("hover-by", ElementState::HOVER),
    ("active-by", ElementState::ACTIVE),
    ("focus-by", ElementState::FOCUS),
    ("focus-visible-by", ElementState::FOCUS_VISIBLE),
    ("focus-within-by", ElementState::FOCUS_WITHIN),
];

/// The pseudo-classes Sprig supports, for the spec: the ones that take a user end in `()`.
pub fn pseudo_classes() -> impl Iterator<Item = &'static str> {
    PSEUDOS.iter().map(|(n, _)| *n).chain([
        "drop()",
        "nth-child()",
        "nth-last-child()",
        "nth-of-type()",
        "nth-last-of-type()",
        "hover-by()",
        "active-by()",
        "focus-by()",
        "focus-visible-by()",
        "focus-within-by()",
        "not()",
        "is()",
        "where()",
    ])
}

impl Pseudo {
    /// Whether it reads an interaction state, which changes without the tree changing.
    pub fn is_state(self) -> bool {
        matches!(
            self,
            Pseudo::Hover
                | Pseudo::Active
                | Pseudo::Focus
                | Pseudo::FocusVisible
                | Pseudo::FocusWithin
                | Pseudo::By(..)
                | Pseudo::Disabled
                | Pseudo::Enabled
                | Pseudo::Checked
                | Pseudo::Open
                | Pseudo::PlaceholderShown
                | Pseudo::Dragging
                | Pseudo::Drop
                | Pseudo::DropActive
        )
    }

    /// Whether it tests where the element is among its siblings, which adding or removing a sibling changes.
    pub fn is_structural(self) -> bool {
        matches!(
            self,
            Pseudo::FirstChild | Pseudo::LastChild | Pseudo::OnlyChild | Pseudo::Nth { .. } | Pseudo::OnlyOfType
        )
    }
}

/// Reads an `an+b` from what's between a structural pseudo-class's parentheses: `odd`, `even`, `3`, `2n+1`,
/// `-n + 3`, `n`. `None` when it isn't one.
fn an_plus_b(toks: &[Token<'_>]) -> Option<(i32, i32)> {
    // Written out compactly, whitespace dropped: the tokens split `2n+1` as `2n` and `+1`, and `2n-1` as `2n`
    // with the unit `n-1`.
    let mut text = String::new();
    for t in toks {
        match t.tok {
            // A leading sign belongs to what follows it: `+ 3` and `- n` aren't positions.
            Tok::Whitespace if text.ends_with(['+', '-']) && !text.to_ascii_lowercase().contains('n') => return None,
            Tok::Whitespace => {}
            Tok::Ident(s) => text.push_str(s),
            Tok::Delim(c @ ('+' | '-')) => text.push(c),
            Tok::Number(v) | Tok::Dimension(v, _) if v.fract() != 0.0 => return None,
            Tok::Number(v) => {
                let signed = text.ends_with(['+', '-']);
                if v >= 0.0 && !text.is_empty() && !signed {
                    text.push('+');
                }
                text.push_str(&(v as i32).to_string());
            }
            Tok::Dimension(v, unit) => {
                text.push_str(&(v as i32).to_string());
                text.push_str(unit);
            }
            _ => return None,
        }
    }
    let text = text.to_ascii_lowercase();
    let int = |s: &str| -> Option<i32> {
        let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse().ok()
    };
    match text.as_str() {
        "odd" => Some((2, 1)),
        "even" => Some((2, 0)),
        _ => match text.split_once('n') {
            Some((a, b)) => {
                let a = match a {
                    "" | "+" => 1,
                    "-" => -1,
                    a => int(a)?,
                };
                let b = match b {
                    "" => 0,
                    b if b.starts_with(['+', '-']) => int(b)?,
                    _ => return None,
                };
                Some((a, b))
            }
            None => Some((0, int(&text)?)),
        },
    }
}

/// Whether position `p` (from 1) is `a*n + b` for some whole `n` of 0 or more.
fn nth_matches(a: i32, b: i32, p: i32) -> bool {
    if a == 0 {
        return p == b;
    }
    let d = p - b;
    d % a == 0 && d / a >= 0
}

/// A run of simple selectors without combinators: `button.primary:hover`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compound {
    pub tag: Option<Atom>,
    pub id: Option<Atom>,
    pub classes: Vec<Atom>,
    pub attrs: Vec<AttrSel>,
    pub pseudos: Vec<Pseudo>,
    /// Logical pseudo-classes, whose arguments test this same element.
    pub logical: Vec<Logical>,
    /// Two distinct IDs in one compound cannot both match.
    pub impossible: bool,
}

/// The box a selector styles: the element it matches, or one generated inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PseudoElement {
    #[default]
    None = 0,
    /// `::before`, generated as the element's first child.
    Before = 1,
    /// `::after`, generated as its last.
    After = 2,
}

/// A complex selector, stored right to left: `parts[0]` is the subject, and `parts[i].1` says how `parts[i + 1]`
/// relates to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selector {
    pub parts: Vec<(Compound, Combinator)>,
    /// (ids, classes + attributes + pseudo-classes, types), packed so larger compares as more specific.
    pub specificity: u32,
    /// What it styles: the subject itself, or its `::before` or `::after`.
    pub element: PseudoElement,
}

impl Selector {
    pub fn subject(&self) -> &Compound {
        &self.parts[0].0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelectorError {
    pub span: Span,
    pub message: String,
    pub help: Option<String>,
}

fn err(span: Span, message: impl Into<String>, help: Option<&str>) -> SelectorError {
    SelectorError {
        span,
        message: message.into(),
        help: help.map(Into::into),
    }
}

/// Parses a comma-separated selector list. For diagnostics on branches discarded by `:is()` and `:where()`,
/// use [`parse_list_reported`].
pub fn parse_list(toks: &[Token<'_>], atoms: &mut Atoms) -> Result<Vec<Selector>, SelectorError> {
    parse_list_reported(toks, atoms, &mut Vec::new())
}

/// Parses a selector list, also reporting branches discarded by forgiving `:is()` and `:where()` lists.
pub fn parse_list_reported(
    toks: &[Token<'_>],
    atoms: &mut Atoms,
    warnings: &mut Vec<SelectorError>,
) -> Result<Vec<Selector>, SelectorError> {
    logical::items(toks)
        .map(|part| parse_one(part, atoms, 0, warnings))
        .collect()
}

fn parse_one(
    toks: &[Token<'_>],
    atoms: &mut Atoms,
    depth: u32,
    warnings: &mut Vec<SelectorError>,
) -> Result<Selector, SelectorError> {
    let toks = trim_ws(toks);
    let Some(first) = toks.first() else {
        return Err(err(Span::default(), "empty selector", Some("remove the extra comma")));
    };
    let mut left_to_right: Vec<(Compound, Option<Combinator>)> = Vec::new();
    let mut cur = Compound::default();
    let mut cur_empty = true;
    let mut pending: Option<Combinator> = None;
    let mut i = 0;
    let (mut ids, mut classes, mut types) = (0u32, 0u32, 0u32);
    let mut element = PseudoElement::None;
    while i < toks.len() {
        let t = toks[i];
        if element != PseudoElement::None {
            return Err(err(
                t.span,
                "a pseudo-element must end its selector",
                Some("put pseudo-classes before it: `a:hover::before`"),
            ));
        }
        match t.tok {
            Tok::Whitespace | Tok::Delim('>') => {
                let is_child = t.tok == Tok::Delim('>');
                if !cur_empty {
                    left_to_right.push((std::mem::take(&mut cur), pending.take()));
                    cur_empty = true;
                }
                if is_child {
                    if left_to_right.is_empty() || pending == Some(Combinator::Child) {
                        return Err(err(t.span, "`>` needs a selector on each side", None));
                    }
                    pending = Some(Combinator::Child);
                } else if pending.is_none() && !left_to_right.is_empty() {
                    pending = Some(Combinator::Descendant);
                }
                i += 1;
                continue;
            }
            Tok::Delim(c @ ('+' | '~')) => {
                return Err(err(
                    t.span,
                    format!("the sibling combinator `{c}` isn't supported"),
                    Some("add a class to the element instead; sibling combinators make one change restyle many nodes"),
                ));
            }
            Tok::Ident(name) => {
                if !cur_empty {
                    return Err(err(
                        t.span,
                        format!("`{name}` must come first in its compound selector"),
                        None,
                    ));
                }
                cur.tag = Some(atoms.intern(&lowercase(name)));
                types += 1;
            }
            Tok::Delim('*') => {
                if !cur_empty {
                    return Err(err(t.span, "`*` must come first in its compound selector", None));
                }
            }
            Tok::Hash(name) => {
                let id = atoms.intern(name);
                cur.impossible |= cur.id.is_some_and(|old| old != id);
                cur.id = Some(id);
                ids += 1;
            }
            Tok::Delim('.') => match toks.get(i + 1).map(|t| t.tok) {
                Some(Tok::Ident(name)) => {
                    cur.classes.push(atoms.intern(name));
                    classes += 1;
                    i += 1;
                }
                _ => return Err(err(t.span, "`.` must be followed by a class name", None)),
            },
            Tok::Colon => {
                // `::before` and `::after`, and their one-colon spellings from before there were two.
                let double = toks.get(i + 1).map(|t| t.tok) == Some(Tok::Colon);
                let at = i + 1 + double as usize;
                let named = match toks.get(at).map(|t| t.tok) {
                    Some(Tok::Ident(n)) if n.eq_ignore_ascii_case("before") => Some(PseudoElement::Before),
                    Some(Tok::Ident(n)) if n.eq_ignore_ascii_case("after") => Some(PseudoElement::After),
                    _ => None,
                };
                if let Some(e) = named {
                    element = e;
                    types += 1;
                    i = at + 1;
                    cur_empty = false;
                    continue;
                }
                if double {
                    let name = match toks.get(at).map(|t| t.tok) {
                        Some(Tok::Ident(n) | Tok::Function(n)) => format!("`::{}`", n.to_ascii_lowercase()),
                        _ => "that pseudo-element".to_owned(),
                    };
                    return Err(err(
                        t.span,
                        format!("{name} isn't a pseudo-element Sprig supports"),
                        Some("Sprig supports ::before and ::after; use a real element for anything else"),
                    ));
                }
                let (name, span) = match toks.get(i + 1) {
                    Some(Token {
                        tok: Tok::Ident(n),
                        span,
                    }) => (n.to_ascii_lowercase(), *span),
                    Some(Token {
                        tok: Tok::Function(n),
                        span,
                    }) => {
                        let n = n.to_ascii_lowercase();
                        if matches!(n.as_str(), "not" | "is" | "where") {
                            let close = logical::close(toks, i + 1)?;
                            let (logic, specificity) =
                                logical::parse(&n, &toks[i + 2..close], *span, atoms, depth, warnings)?;
                            ids += specificity >> 20;
                            classes += (specificity >> 10) & 1023;
                            types += specificity & 1023;
                            cur.logical.push(logic);
                            i = close + 1;
                            cur_empty = false;
                            continue;
                        }
                        if n == "drop" {
                            // `:drop(active)`, the target a drag would land on; `:drop(valid)`, any that takes it.
                            let close = toks[i..]
                                .iter()
                                .position(|t| t.tok == Tok::RParen)
                                .map(|p| i + p)
                                .ok_or_else(|| err(*span, "`:drop(` is never closed", None))?;
                            let mut args = toks[i + 2..close].iter().filter(|t| t.tok != Tok::Whitespace);
                            let pseudo = match (args.next().map(|t| t.tok), args.next()) {
                                (Some(Tok::Ident(w)), None) if w.eq_ignore_ascii_case("active") => Pseudo::DropActive,
                                (Some(Tok::Ident(w)), None) if w.eq_ignore_ascii_case("valid") => Pseudo::Drop,
                                _ => {
                                    return Err(err(
                                        *span,
                                        "`:drop()` takes `active` or `valid`",
                                        Some("`:drop(active)` is the target a drag would land on"),
                                    ));
                                }
                            };
                            cur.pseudos.push(pseudo);
                            classes += 1;
                            i = close + 1;
                            cur_empty = false;
                            continue;
                        }
                        if let Some(&(_, state)) = PSEUDOS_BY.iter().find(|(p, _)| *p == n) {
                            // One user, a whole number from 1, up to the `)`.
                            let close = toks[i..]
                                .iter()
                                .position(|t| t.tok == Tok::RParen)
                                .map(|p| i + p)
                                .ok_or_else(|| err(*span, format!("`:{n}(` is never closed"), None))?;
                            let mut args = toks[i + 2..close].iter().filter(|t| t.tok != Tok::Whitespace);
                            let user = match (args.next().map(|t| t.tok), args.next()) {
                                (Some(Tok::Number(v)), None)
                                    if v.fract() == 0.0 && (1.0..=USERS as f32).contains(&v) =>
                                {
                                    v as u8
                                }
                                _ => {
                                    return Err(err(
                                        *span,
                                        format!("`:{n}()` takes a user, a whole number from 1 to {USERS}"),
                                        Some(&format!("`:{n}(1)` is the first user's")),
                                    ));
                                }
                            };
                            cur.pseudos.push(Pseudo::By(state, 1 << (user - 1)));
                            classes += 1;
                            i = close + 1;
                            cur_empty = false;
                            continue;
                        }
                        if let Some(&(_, last, of_type)) = PSEUDOS_NTH.iter().find(|(p, _, _)| *p == n) {
                            let close = toks[i..]
                                .iter()
                                .position(|t| t.tok == Tok::RParen)
                                .map(|p| i + p)
                                .ok_or_else(|| err(*span, format!("`:{n}(` is never closed"), None))?;
                            let args = &toks[i + 2..close];
                            if args
                                .iter()
                                .any(|t| matches!(t.tok, Tok::Ident(w) if w.eq_ignore_ascii_case("of")))
                            {
                                return Err(err(
                                    *span,
                                    format!("`:{n}(... of S)` isn't supported"),
                                    Some("count all the siblings, or add a class to the elements instead"),
                                ));
                            }
                            let Some((a, b)) = an_plus_b(args) else {
                                return Err(err(
                                    *span,
                                    format!("`:{n}()` takes a position: `odd`, `even`, `3`, `2n+1` or `-n+3`"),
                                    None,
                                ));
                            };
                            cur.pseudos.push(Pseudo::Nth { a, b, last, of_type });
                            classes += 1;
                            i = close + 1;
                            cur_empty = false;
                            continue;
                        }
                        return Err(err(
                            *span,
                            format!("`:{n}()` isn't supported"),
                            Some(
                                "use :not(), :is() or :where() with compound selectors, or a supported state or position test",
                            ),
                        ));
                    }
                    _ => return Err(err(t.span, "`:` must be followed by a pseudo-class", None)),
                };
                match PSEUDOS.iter().find(|(n, _)| *n == name) {
                    Some(&(_, p)) => cur.pseudos.push(p),
                    None => {
                        let list = PSEUDOS
                            .iter()
                            .map(|(n, _)| format!(":{n}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        let help = match sprig_dom::diag::suggest(&name, pseudo_classes()) {
                            Some(s) => format!("did you mean `:{s}`?"),
                            None => format!("Sprig supports {list}"),
                        };
                        return Err(err(
                            span,
                            format!("`:{name}` isn't a pseudo-class Sprig supports"),
                            Some(&help),
                        ));
                    }
                }
                classes += 1;
                i += 1;
            }
            Tok::LBracket => {
                let close = toks[i..]
                    .iter()
                    .position(|t| t.tok == Tok::RBracket)
                    .map(|p| i + p)
                    .ok_or_else(|| err(t.span, "`[` is never closed", None))?;
                cur.attrs.push(attribute(&toks[i + 1..close], t.span, atoms)?);
                classes += 1;
                i = close;
            }
            _ => return Err(err(t.span, "unexpected token in a selector", None)),
        }
        cur_empty = false;
        i += 1;
    }
    if cur_empty {
        return Err(err(first.span, "selector ends with a combinator", None));
    }
    left_to_right.push((cur, pending));
    // Right to left: each compound's combinator says how the next (leftward) compound relates to it.
    let n = left_to_right.len();
    let mut parts = Vec::with_capacity(n);
    for k in (0..n).rev() {
        let comb = if k > 0 {
            left_to_right[k].1.unwrap_or(Combinator::Descendant)
        } else {
            Combinator::Descendant
        };
        parts.push((left_to_right[k].0.clone(), comb));
    }
    Ok(Selector {
        parts,
        specificity: (ids.min(1023) << 20) | (classes.min(1023) << 10) | types.min(1023),
        element,
    })
}

fn trim_ws<'t, 'a>(mut toks: &'t [Token<'a>]) -> &'t [Token<'a>] {
    while toks.first().is_some_and(|t| t.tok == Tok::Whitespace) {
        toks = &toks[1..];
    }
    while toks.last().is_some_and(|t| t.tok == Tok::Whitespace) {
        toks = &toks[..toks.len() - 1];
    }
    toks
}

fn attribute(toks: &[Token<'_>], span: Span, atoms: &mut Atoms) -> Result<AttrSel, SelectorError> {
    let toks: Vec<_> = toks.iter().filter(|t| t.tok != Tok::Whitespace).collect();
    let bad = || {
        err(
            span,
            "attribute selectors are `[name]` or `[name=\"value\"]` (also ~= |= ^= $= *=)",
            None,
        )
    };
    let name = match toks.first().map(|t| t.tok) {
        Some(Tok::Ident(n)) => atoms.intern(&lowercase(n)),
        _ => return Err(bad()),
    };
    if toks.len() == 1 {
        return Ok(AttrSel {
            name,
            op: AttrOp::Exists,
        });
    }
    let (op, rest) = match (toks.get(1).map(|t| t.tok), toks.get(2).map(|t| t.tok)) {
        (Some(Tok::Delim('=')), _) => ('=', 2),
        (Some(Tok::Delim(c @ ('~' | '|' | '^' | '$' | '*'))), Some(Tok::Delim('='))) => (c, 3),
        _ => return Err(bad()),
    };
    let value = match toks.get(rest).map(|t| t.tok) {
        Some(Tok::Str(s) | Tok::Ident(s)) if toks.len() == rest + 1 => s.to_string(),
        _ => return Err(bad()),
    };
    let op = match op {
        '=' => AttrOp::Equals(value),
        '~' => AttrOp::Includes(value),
        '|' => AttrOp::DashMatch(value),
        '^' => AttrOp::Prefix(value),
        '$' => AttrOp::Suffix(value),
        _ => AttrOp::Substring(value),
    };
    Ok(AttrSel { name, op })
}

/// Atoms matching needs, interned once per document.
#[derive(Debug)]
pub struct MatchAtoms {
    pub disabled: Atom,
    /// Positions among siblings found so far: make one `MatchAtoms` per pass over a tree that doesn't change,
    /// as the cascade does, for these to hold.
    nth: RefCell<NthCache>,
}

impl MatchAtoms {
    pub fn new(atoms: &mut Atoms) -> MatchAtoms {
        MatchAtoms {
            disabled: atoms.intern("disabled"),
            nth: RefCell::default(),
        }
    }
}

/// What `:nth-*` matching found: the cascade styles siblings one after another, so each one's position is the
/// one before's plus one, and counting from the end is the parent's count less that. Without it, striping n rows
/// would walk n²/2 siblings.
#[derive(Debug, Default)]
struct NthCache {
    /// The last few elements' positions from the first: (element, counting its type only, position).
    recent: Vec<(NodeId, bool, i32)>,
    /// The elements in a parent: (parent, the type counted or `None` for all, how many).
    counts: Vec<(NodeId, Option<Atom>, i32)>,
}

/// How many [`NthCache::recent`] keeps: enough for a few selectors' kinds at once.
const NTH_RECENT: usize = 8;

/// Whether `sel` matches element `node`.
pub fn matches(sel: &Selector, tree: &Tree, node: NodeId, ma: &MatchAtoms) -> bool {
    match_from(sel, 0, tree, node, ma)
}

fn match_from(sel: &Selector, idx: usize, tree: &Tree, node: NodeId, ma: &MatchAtoms) -> bool {
    let (compound, comb) = &sel.parts[idx];
    if !compound_matches(compound, tree, node, ma) {
        return false;
    }
    if idx + 1 == sel.parts.len() {
        return true;
    }
    match comb {
        Combinator::Child => parent_element(tree, node).is_some_and(|p| match_from(sel, idx + 1, tree, p, ma)),
        Combinator::Descendant => {
            let mut cur = parent_element(tree, node);
            while let Some(p) = cur {
                if match_from(sel, idx + 1, tree, p, ma) {
                    return true;
                }
                cur = parent_element(tree, p);
            }
            false
        }
    }
}

fn parent_element(tree: &Tree, node: NodeId) -> Option<NodeId> {
    let p = tree.node(node).parent()?;
    tree.element(p).map(|_| p)
}

/// Where element `node` is among its element siblings, from 1: from the last when `last`, and among those with
/// its tag only when `of_type`. Walks the siblings on that side.
fn position(tree: &Tree, node: NodeId, last: bool, of_type: bool, ma: &MatchAtoms) -> i32 {
    let tag = tree.element(node).map(|e| e.tag);
    let counts = |e: &sprig_dom::Element| !of_type || Some(e.tag) == tag;
    let mut cache = ma.nth.borrow_mut();
    // From the first: back to the start, or to a sibling whose position is known.
    let mut from_start = 1;
    let mut cur = node;
    while let Some(s) = tree.node(cur).prev_sibling() {
        if let Some(e) = tree.element(s)
            && counts(e)
        {
            if let Some(&(_, _, p)) = cache.recent.iter().find(|&&(n, t, _)| n == s && t == of_type) {
                from_start += p;
                break;
            }
            from_start += 1;
        }
        cur = s;
    }
    if !cache.recent.iter().any(|&(n, t, _)| n == node && t == of_type) {
        if cache.recent.len() == NTH_RECENT {
            cache.recent.remove(0);
        }
        cache.recent.push((node, of_type, from_start));
    }
    if !last {
        return from_start;
    }
    // From the last: the parent's count, made once, less the elements before.
    let Some(parent) = tree.node(node).parent() else {
        return 1;
    };
    let key = of_type.then_some(tag).flatten();
    let total = match cache.counts.iter().find(|&&(p, t, _)| p == parent && t == key) {
        Some(&(_, _, n)) => n,
        None => {
            let n = tree
                .children(parent)
                .filter(|&c| tree.element(c).is_some_and(counts))
                .count() as i32;
            cache.counts.push((parent, key, n));
            n
        }
    };
    total - from_start + 1
}

fn element_siblings(tree: &Tree, node: NodeId, forward: bool) -> bool {
    let mut cur = node;
    loop {
        let n = tree.node(cur);
        let next = if forward { n.next_sibling() } else { n.prev_sibling() };
        match next {
            Some(s) if tree.element(s).is_some() => return true,
            Some(s) => cur = s,
            None => return false,
        }
    }
}

fn compound_matches(c: &Compound, tree: &Tree, node: NodeId, ma: &MatchAtoms) -> bool {
    if c.impossible {
        return false;
    }
    let n = tree.node(node);
    let Some(e) = n.element() else { return false };
    if c.tag.is_some_and(|t| t != e.tag) {
        return false;
    }
    if c.id.is_some() && c.id != e.id {
        return false;
    }
    if !c.classes.iter().all(|&cl| e.has_class(cl)) {
        return false;
    }
    for a in &c.attrs {
        let Some(attr) = e.attr(a.name) else { return false };
        let v = attr.value.as_str();
        let ok = match &a.op {
            AttrOp::Exists => true,
            AttrOp::Equals(s) => v == s,
            AttrOp::Includes(s) => v.split_ascii_whitespace().any(|w| w == s),
            AttrOp::DashMatch(s) => v == s || v.strip_prefix(s.as_str()).is_some_and(|r| r.starts_with('-')),
            AttrOp::Prefix(s) => !s.is_empty() && v.starts_with(s.as_str()),
            AttrOp::Suffix(s) => !s.is_empty() && v.ends_with(s.as_str()),
            AttrOp::Substring(s) => !s.is_empty() && v.contains(s.as_str()),
        };
        if !ok {
            return false;
        }
    }
    for p in &c.pseudos {
        let ok = match p {
            Pseudo::Hover => n.state.contains(ElementState::HOVER),
            Pseudo::Active => n.state.contains(ElementState::ACTIVE),
            Pseudo::Focus => n.state.contains(ElementState::FOCUS),
            Pseudo::FocusVisible => n.state.contains(ElementState::FOCUS_VISIBLE),
            Pseudo::FocusWithin => n.state.contains(ElementState::FOCUS_WITHIN),
            Pseudo::By(state, users) => n.users.get(*state) & users != 0,
            Pseudo::Disabled => e.attr(ma.disabled).is_some(),
            Pseudo::Enabled => e.attr(ma.disabled).is_none(),
            Pseudo::Checked => n.state.contains(ElementState::CHECKED),
            Pseudo::Open => n.state.contains(ElementState::OPEN),
            Pseudo::PlaceholderShown => n.state.contains(ElementState::PLACEHOLDER_SHOWN),
            Pseudo::Dragging => n.state.contains(ElementState::DRAGGING),
            Pseudo::Drop => n.state.contains(ElementState::DROP),
            Pseudo::DropActive => n.state.contains(ElementState::DROP_ACTIVE),
            Pseudo::FirstChild => !element_siblings(tree, node, false),
            Pseudo::LastChild => !element_siblings(tree, node, true),
            Pseudo::OnlyChild => !element_siblings(tree, node, false) && !element_siblings(tree, node, true),
            &Pseudo::Nth { a, b, last, of_type } => nth_matches(a, b, position(tree, node, last, of_type, ma)),
            Pseudo::OnlyOfType => {
                position(tree, node, true, true, ma) == 1 && position(tree, node, false, true, ma) == 1
            }
            Pseudo::Root => n
                .parent()
                .is_some_and(|p| matches!(tree.node(p).kind, NodeKind::Document)),
        };
        if !ok {
            return false;
        }
    }
    c.logical.iter().all(|logic| logic.matches(tree, node, ma))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token::tokenize;
    use sprig_dom::{SourceId, parse};

    fn sel(s: &str, atoms: &mut Atoms) -> Result<Vec<Selector>, SelectorError> {
        parse_list(&tokenize(s), atoms)
    }

    #[test]
    fn specificity_orders_like_css() {
        let mut a = Atoms::default();
        let s = |src: &str, a: &mut Atoms| sel(src, a).unwrap()[0].specificity;
        assert!(s("#x", &mut a) > s(".a.b.c", &mut a));
        assert!(s(".a", &mut a) > s("div span", &mut a));
        assert_eq!(s("div > p.x:hover[data-y]", &mut a), (3 << 10) | 2);
    }

    #[test]
    fn pseudo_elements_end_a_selector_and_count_as_a_type() {
        let mut a = Atoms::default();
        let one = sel("a.x:hover::before", &mut a).unwrap();
        assert_eq!(one[0].element, PseudoElement::Before);
        assert_eq!(one[0].specificity, (2 << 10) | 2);
        assert_eq!(sel("p:after", &mut a).unwrap()[0].element, PseudoElement::After);
        let bare = sel("::AFTER", &mut a).unwrap();
        assert_eq!(bare[0].element, PseudoElement::After);
        assert_eq!(bare[0].subject(), &Compound::default());
        assert_eq!(sel("p", &mut a).unwrap()[0].element, PseudoElement::None);
    }

    #[test]
    fn refuses_with_reasons() {
        let mut a = Atoms::default();
        assert!(sel("a + b", &mut a).unwrap_err().message.contains("sibling"));
        assert!(
            sel("p::placeholder", &mut a)
                .unwrap_err()
                .message
                .contains("isn't a pseudo-element")
        );
        assert!(
            sel("p::before:hover", &mut a)
                .unwrap_err()
                .message
                .contains("must end its selector")
        );
        assert!(
            sel("li:nth-child(2 of .x)", &mut a)
                .unwrap_err()
                .message
                .contains("of S")
        );
        assert!(sel("li:nth-child(2n+)", &mut a).is_err());
        assert!(sel("li:nth-child(1.5)", &mut a).is_err());
        assert!(sel("li:nth-child()", &mut a).is_err());
        assert_eq!(
            sel(":hovr", &mut a).unwrap_err().help.as_deref(),
            Some("did you mean `:hover`?")
        );
        assert!(sel("a,", &mut a).is_err());
        assert!(sel("> a", &mut a).is_err());
    }

    /// `:hover-by(n)` and the others name one user, a whole number from 1 to 8, and count as a pseudo-class.
    #[test]
    fn user_pseudo_classes() {
        let mut a = Atoms::default();
        let one = sel("button:focus-within-by( 2 ).x", &mut a).unwrap();
        assert_eq!(one[0].subject().pseudos, [Pseudo::By(ElementState::FOCUS_WITHIN, 0b10)]);
        assert_eq!(one[0].specificity, (2 << 10) | 1);
        assert_eq!(sel(":hover-by(8), :active-by(1)", &mut a).unwrap().len(), 2);
        for bad in [
            ":hover-by(0)",
            ":hover-by(9)",
            ":hover-by(1.5)",
            ":hover-by(x)",
            ":hover-by()",
            ":hover-by(1 2)",
        ] {
            let e = sel(bad, &mut a).unwrap_err();
            assert!(e.message.contains("takes a user"), "{bad}: {}", e.message);
        }
        assert!(sel(":hover-by(1", &mut a).is_err());
    }

    #[test]
    fn matches_against_a_tree() {
        let mut atoms = Atoms::default();
        let html = r#"<main id="m"><ul class="list"><li class="a">1</li><li data-k="x y" disabled>2</li></ul></main>"#;
        let m = parse(SourceId(0), html, &mut atoms);
        let ma = MatchAtoms::new(&mut atoms);
        let t = &m.tree;
        let lis: Vec<_> = t
            .descendants(t.root())
            .filter(|&n| t.element(n).is_some_and(|e| atoms.name(e.tag) == "li"))
            .collect();
        let check = |s: &str, atoms: &mut Atoms| -> Vec<bool> {
            let sel = &sel(s, atoms).unwrap()[0];
            lis.iter().map(|&n| matches(sel, t, n, &ma)).collect()
        };
        assert_eq!(check("li", &mut atoms), [true, true]);
        assert_eq!(check("#m li.a", &mut atoms), [true, false]);
        assert_eq!(check("main > li", &mut atoms), [false, false]);
        assert_eq!(check(".list > li:last-child", &mut atoms), [false, true]);
        assert_eq!(check("[data-k~=y]", &mut atoms), [false, true]);
        assert_eq!(check("li:disabled", &mut atoms), [false, true]);
        assert_eq!(check(":root li:first-child", &mut atoms), [true, false]);
    }

    #[test]
    fn reads_positions() {
        let ab = |s: &str| an_plus_b(&tokenize(s));
        for (src, want) in [
            ("odd", (2, 1)),
            ("EVEN", (2, 0)),
            ("3", (0, 3)),
            ("+3", (0, 3)),
            ("-2", (0, -2)),
            ("n", (1, 0)),
            ("-n+3", (-1, 3)),
            ("2n+1", (2, 1)),
            ("2n + 1", (2, 1)),
            ("2n-1", (2, -1)),
            ("2n - 1", (2, -1)),
            ("+n", (1, 0)),
            ("-3n", (-3, 0)),
            ("10n+0", (10, 0)),
        ] {
            assert_eq!(ab(src), Some(want), "{src}");
        }
        for bad in [
            "", "2n+", "n2", "1.5", "2m+1", "odd 1", "2n+1n", "+ 3", "- n + 3", "3 2",
        ] {
            assert_eq!(ab(bad), None, "{bad}");
        }
    }

    /// Positions remembered over a pass are the ones counted afresh, whatever order elements are asked about
    /// in: siblings in turn (as the cascade goes), backwards, or jumping about, in lists nested in each other.
    #[test]
    fn remembered_positions_are_counted_ones() {
        let mut atoms = Atoms::default();
        let mut html = String::from("<div>");
        let mut seed = 7u32;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for i in 0..60 {
            html.push_str(match next() % 5 {
                0 => "<p>x</p>",
                1 => "text",
                2 => "<ul><li>a</li><b>b</b><li>c</li></ul>",
                _ => "<li>y</li>",
            });
            if i % 17 == 0 {
                html.push_str("<section><li>1</li><li>2</li>t<p>3</p><li>4</li></section>");
            }
        }
        html.push_str("</div>");
        let m = parse(SourceId(0), &html, &mut atoms);
        let t = &m.tree;
        let els: Vec<_> = t.descendants(t.root()).filter(|&n| t.element(n).is_some()).collect();
        let sels: Vec<Selector> = [
            ":nth-child(odd)",
            ":nth-child(3n+2)",
            ":nth-last-child(-n+4)",
            ":nth-of-type(2n)",
            ":nth-last-of-type(3)",
            ":first-of-type",
            ":last-of-type",
            ":only-of-type",
        ]
        .iter()
        .map(|s| sel(s, &mut atoms).unwrap().remove(0))
        .collect();
        let fresh = |atoms: &mut Atoms, n| -> Vec<bool> {
            sels.iter().map(|s| matches(s, t, n, &MatchAtoms::new(atoms))).collect()
        };
        let want: Vec<Vec<bool>> = els.iter().map(|&n| fresh(&mut atoms, n)).collect();
        let mut orders: Vec<Vec<usize>> = vec![(0..els.len()).collect(), (0..els.len()).rev().collect()];
        let mut jumpy: Vec<usize> = (0..els.len()).collect();
        for i in (1..jumpy.len()).rev() {
            jumpy.swap(i, next() as usize % (i + 1));
        }
        orders.push(jumpy);
        for order in orders {
            let ma = MatchAtoms::new(&mut atoms);
            for &i in &order {
                let got: Vec<bool> = sels.iter().map(|s| matches(s, t, els[i], &ma)).collect();
                assert_eq!(got, want[i], "element {i}");
            }
        }
    }

    #[test]
    fn counts_siblings() {
        let mut atoms = Atoms::default();
        let html = "<ul><li>1</li><p>a</p><li>2</li>text<li>3</li><p>b</p><li>4</li><li>5</li></ul>";
        let m = parse(SourceId(0), html, &mut atoms);
        let ma = MatchAtoms::new(&mut atoms);
        let t = &m.tree;
        let kids: Vec<_> = t
            .descendants(t.root())
            .filter(|&n| t.element(n).is_some_and(|e| matches!(atoms.name(e.tag), "li" | "p")))
            .collect();
        assert_eq!(kids.len(), 7);
        let check = |s: &str, atoms: &mut Atoms| -> String {
            let sel = &sel(s, atoms).unwrap()[0];
            kids.iter()
                .map(|&n| if matches(sel, t, n, &ma) { '1' } else { '.' })
                .collect()
        };
        // In order: li p li li p li li; text between doesn't count.
        assert_eq!(check(":nth-child(odd)", &mut atoms), "1.1.1.1");
        assert_eq!(check(":nth-child(even)", &mut atoms), ".1.1.1.");
        assert_eq!(check(":nth-child(3)", &mut atoms), "..1....");
        assert_eq!(check(":nth-child(-n+3)", &mut atoms), "111....");
        assert_eq!(check(":nth-child(3n+1)", &mut atoms), "1..1..1");
        assert_eq!(check(":nth-child(n+5)", &mut atoms), "....111");
        assert_eq!(check(":nth-child(0)", &mut atoms), ".......");
        assert_eq!(check(":nth-last-child(2)", &mut atoms), ".....1.");
        assert_eq!(check("li:nth-of-type(2)", &mut atoms), "..1....");
        assert_eq!(check("li:nth-of-type(odd)", &mut atoms), "1..1..1");
        assert_eq!(check(":nth-last-of-type(1)", &mut atoms), "....1.1");
        assert_eq!(check(":first-of-type", &mut atoms), "11.....");
        assert_eq!(check(":last-of-type", &mut atoms), "....1.1");
        assert_eq!(check(":only-of-type", &mut atoms), ".......");
        // Each is a class's worth of specificity.
        assert_eq!(
            sel("li:nth-child(2n)", &mut atoms).unwrap()[0].specificity,
            (1 << 10) | 1
        );
    }
}

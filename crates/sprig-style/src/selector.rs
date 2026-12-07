//! Selectors: compounds of type, class, id, attribute and pseudo-class tests joined by descendant and child
//! combinators. Sibling combinators and `:nth-*` are left out on purpose: they make one change restyle arbitrarily
//! many nodes.

use sprig_dom::{Atom, Atoms, ElementState, NodeId, NodeKind, Span, Tree, USERS};

use crate::token::{Tok, Token, lowercase};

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
    PlaceholderShown,
    FirstChild,
    LastChild,
    OnlyChild,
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
    ("placeholder-shown", Pseudo::PlaceholderShown),
    ("first-child", Pseudo::FirstChild),
    ("last-child", Pseudo::LastChild),
    ("only-child", Pseudo::OnlyChild),
    ("root", Pseudo::Root),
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
        "hover-by()",
        "active-by()",
        "focus-by()",
        "focus-visible-by()",
        "focus-within-by()",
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
                | Pseudo::PlaceholderShown
        )
    }
}

/// A run of simple selectors without combinators: `button.primary:hover`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compound {
    pub tag: Option<Atom>,
    pub id: Option<Atom>,
    pub classes: Vec<Atom>,
    pub attrs: Vec<AttrSel>,
    pub pseudos: Vec<Pseudo>,
}

/// A complex selector, stored right to left: `parts[0]` is the subject, and `parts[i].1` says how `parts[i + 1]`
/// relates to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selector {
    pub parts: Vec<(Compound, Combinator)>,
    /// (ids, classes + attributes + pseudo-classes, types), packed so larger compares as more specific.
    pub specificity: u32,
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

/// Parses a comma-separated selector list.
pub fn parse_list(toks: &[Token<'_>], atoms: &mut Atoms) -> Result<Vec<Selector>, SelectorError> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, t) in toks.iter().enumerate() {
        if t.tok == Tok::Comma {
            out.push(parse_one(&toks[start..i], atoms)?);
            start = i + 1;
        }
    }
    out.push(parse_one(&toks[start..], atoms)?);
    Ok(out)
}

fn parse_one(toks: &[Token<'_>], atoms: &mut Atoms) -> Result<Selector, SelectorError> {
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
    while i < toks.len() {
        let t = toks[i];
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
                cur.id = Some(atoms.intern(name));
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
                if toks.get(i + 1).map(|t| t.tok) == Some(Tok::Colon) {
                    return Err(err(
                        t.span,
                        "pseudo-elements (`::`) aren't supported",
                        Some("use a real element for the content"),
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
                        let help = if n.starts_with("nth") {
                            "`:nth-*` isn't supported; add a class to the elements instead"
                        } else {
                            "functional pseudo-classes aren't supported"
                        };
                        return Err(err(*span, format!("`:{n}()` isn't supported"), Some(help)));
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
#[derive(Clone, Copy, Debug)]
pub struct MatchAtoms {
    pub disabled: Atom,
}

impl MatchAtoms {
    pub fn new(atoms: &mut Atoms) -> MatchAtoms {
        MatchAtoms {
            disabled: atoms.intern("disabled"),
        }
    }
}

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
            Pseudo::PlaceholderShown => n.state.contains(ElementState::PLACEHOLDER_SHOWN),
            Pseudo::FirstChild => !element_siblings(tree, node, false),
            Pseudo::LastChild => !element_siblings(tree, node, true),
            Pseudo::OnlyChild => !element_siblings(tree, node, false) && !element_siblings(tree, node, true),
            Pseudo::Root => n
                .parent()
                .is_some_and(|p| matches!(tree.node(p).kind, NodeKind::Document)),
        };
        if !ok {
            return false;
        }
    }
    true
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
    fn refuses_with_reasons() {
        let mut a = Atoms::default();
        assert!(sel("a + b", &mut a).unwrap_err().message.contains("sibling"));
        assert!(
            sel("p::before", &mut a)
                .unwrap_err()
                .message
                .contains("pseudo-elements")
        );
        assert!(
            sel("li:nth-child(2)", &mut a)
                .unwrap_err()
                .message
                .contains("nth-child")
        );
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
}

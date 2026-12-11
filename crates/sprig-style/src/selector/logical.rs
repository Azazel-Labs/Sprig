//! Logical pseudo-classes and their bounded, compound-only argument lists.

use super::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Logical {
    Not(Vec<Compound>),
    Is(Vec<Compound>),
    Where(Vec<Compound>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubjectKey {
    Id(Atom),
    Class(Atom),
    Tag(Atom),
}

impl Logical {
    pub fn arguments(&self) -> &[Compound] {
        match self {
            Self::Not(v) | Self::Is(v) | Self::Where(v) => v,
        }
    }

    pub(super) fn matches(&self, tree: &Tree, node: NodeId, ma: &MatchAtoms) -> bool {
        let any = self.arguments().iter().any(|c| compound_matches(c, tree, node, ma));
        if matches!(self, Self::Not(_)) { !any } else { any }
    }
}

impl Compound {
    /// A union of buckets that contains every possible match; false means a universal bucket is needed.
    pub(crate) fn candidate_keys(&self, out: &mut Vec<SubjectKey>) -> bool {
        if self.impossible {
            return true;
        }
        let key = self
            .id
            .map(SubjectKey::Id)
            .or_else(|| self.classes.first().copied().map(SubjectKey::Class))
            .or_else(|| self.tag.map(SubjectKey::Tag));
        if let Some(key) = key {
            if !out.contains(&key) {
                out.push(key);
            }
            return true;
        }
        for logic in &self.logical {
            if matches!(logic, Logical::Not(_)) {
                continue;
            }
            let start = out.len();
            if logic.arguments().iter().all(|c| c.candidate_keys(out)) {
                return true;
            }
            out.truncate(start);
        }
        false
    }

    /// Visits this compound and the same-element tests nested inside its logical pseudo-classes.
    pub fn visit(&self, f: &mut impl FnMut(&Compound)) {
        f(self);
        for logic in &self.logical {
            for c in logic.arguments() {
                c.visit(f);
            }
        }
    }
}

/// Split only at commas outside functions and attribute tests.
pub(super) fn items<'t, 'a>(toks: &'t [Token<'a>]) -> impl Iterator<Item = &'t [Token<'a>]> {
    let mut remaining = Some(toks);
    std::iter::from_fn(move || {
        let toks = remaining.take()?;
        let mut depth = 0u32;
        for (i, t) in toks.iter().enumerate() {
            match t.tok {
                Tok::Function(_) | Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth = depth.saturating_sub(1),
                Tok::Comma if depth == 0 => {
                    remaining = Some(&toks[i + 1..]);
                    return Some(&toks[..i]);
                }
                _ => {}
            }
        }
        Some(toks)
    })
}

pub(super) fn close(toks: &[Token<'_>], open: usize) -> Result<usize, SelectorError> {
    let mut depth = 0u32;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match t.tok {
            Tok::Function(_) | Tok::LParen => depth += 1,
            Tok::RParen => {
                depth -= 1;
                if depth == 0 {
                    return Ok(i);
                }
            }
            _ => {}
        }
    }
    Err(err(
        toks[open].span,
        "selector function is never closed",
        Some("add its closing `)`"),
    ))
}

pub(super) fn parse(
    name: &str,
    toks: &[Token<'_>],
    span: Span,
    atoms: &mut Atoms,
    depth: u32,
    warnings: &mut Vec<SelectorError>,
) -> Result<(Logical, u32), SelectorError> {
    if depth >= 32 {
        return Err(err(
            span,
            "logical selector nesting exceeds 32 levels",
            Some("flatten the selector's nested functions"),
        ));
    }
    let mut args = Vec::new();
    let mut specificity = 0;
    if trim_ws(toks).is_empty() && name != "not" {
        return Ok((
            if name == "is" {
                Logical::Is(args)
            } else {
                Logical::Where(args)
            },
            0,
        ));
    }
    for part in items(toks) {
        let parsed = parse_one(part, atoms, depth + 1, warnings).and_then(|s| {
            if s.parts.len() != 1 || s.element != PseudoElement::None {
                Err(err(
                    part.first().map_or(span, |t| t.span),
                    format!("`:{name}()` takes compound selectors without combinators or pseudo-elements"),
                    Some("put ancestor and child tests outside the function"),
                ))
            } else {
                Ok(s)
            }
        });
        match parsed {
            Ok(mut selector) => {
                specificity = specificity.max(selector.specificity);
                args.push(selector.parts.remove(0).0);
            }
            Err(mut e) if name != "not" => {
                if e.span == Span::default() {
                    e.span = span;
                }
                warnings.push(e);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(match name {
        "not" => (Logical::Not(args), specificity),
        "is" => (Logical::Is(args), specificity),
        _ => (Logical::Where(args), 0),
    })
}

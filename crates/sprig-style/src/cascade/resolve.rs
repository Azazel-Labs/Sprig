//! Cascading declarations into a computed style, and substituting var().

use super::*;

/// Cascades the matched declarations (each with its source, and whether it lives in a style sheet: inline
/// declarations don't outlive the element, so their `var()`s aren't kept) into `style`.
pub(crate) fn cascade_into<'d, I: Iterator<Item = (SourceId, &'d Declaration, bool)>>(
    style: &mut ComputedStyle,
    parent: &ComputedStyle,
    matched: impl Fn() -> I,
    root: Root,
    viewport: (f32, f32),
    work: &mut Work<'_, '_>,
) {
    let ctx = &mut *work.ctx;
    // Custom properties first: everything after may refer to them.
    if matched().any(|(_, d, _)| matches!(d.decl, Decl::Custom(..) | Decl::CustomWide(..))) {
        let custom = &mut *work.custom;
        custom.clear();
        custom.extend(style.custom.iter().cloned());
        for (_, d, _) in matched() {
            match &d.decl {
                Decl::Custom(name, value) => {
                    custom.retain(|(n, _)| n != name);
                    custom.push((name.clone(), value.clone()));
                }
                Decl::CustomWide(name, keyword) => {
                    custom.retain(|(n, _)| n != name);
                    if *keyword != props::CssWide::Initial
                        && let Some((_, inherited)) = parent.custom.iter().find(|(n, _)| n == name)
                    {
                        // A parent's variable references resolve there, before this element can override them.
                        if !inherited.as_bytes().windows(4).any(|s| s.eq_ignore_ascii_case(b"var(")) {
                            custom.push((name.clone(), inherited.clone()));
                        } else if let Some(value) = substitute(inherited, parent, 0) {
                            custom.push((name.clone(), value.into()));
                        }
                    }
                }
                _ => {}
            }
        }
        style.custom = match work.customs.get(&custom[..]) {
            Some(c) => c.clone(),
            None => {
                let c: CustomProperties = custom[..].into();
                work.customs.insert(c.clone());
                c
            }
        };
        custom.clear();
    }
    // Substitute `var()`s, keeping cascade order.
    let resolved = &mut *work.resolved;
    resolved.clear();
    for (src, d, kept) in matched() {
        match &d.decl {
            Decl::Pending { name, value } => {
                let key = (
                    name.as_ptr() as usize,
                    Arc::as_ptr(value).cast::<()>() as usize,
                    Arc::as_ptr(&style.custom).cast::<()>() as usize,
                );
                if kept && let Some(r) = work.vars.get(&key) {
                    resolved.extend(r.decls.iter().flatten().cloned());
                    continue;
                }
                let decls = resolve_var(name, value, style, src, d, ctx);
                resolved.extend(decls.iter().flatten().cloned());
                if kept {
                    work.vars.insert(
                        key,
                        Resolved {
                            _value: value.clone(),
                            _custom: style.custom.clone(),
                            decls,
                        },
                    );
                }
            }
            Decl::Custom(..) | Decl::CustomWide(..) => {}
            other => resolved.push(other.clone()),
        }
    }
    // Font size next: other lengths' `em` and `line-height` depend on it.
    if resolved.iter().any(props::uses_viewport) {
        ctx.viewport_dependent = true;
    }
    for d in resolved.iter().filter(|d| props::is_early(d)) {
        props::apply(style, d, parent, root, viewport);
    }
    for d in resolved.iter().filter(|d| !props::is_early(d)) {
        props::apply(style, d, parent, root, viewport);
    }
}

/// A declaration using `var()`, substituted and parsed; `None` (reported) if it can't be.
pub(crate) fn resolve_var(
    name: &'static str,
    value: &str,
    style: &ComputedStyle,
    src: SourceId,
    d: &Declaration,
    ctx: &mut Ctx<'_>,
) -> Option<Vec<Decl>> {
    match substitute(value, style, 0) {
        Some(text) => {
            let toks = tokenize(&text);
            match props::parse(name, &toks) {
                Ok(decls) => Some(decls),
                Err(e) => {
                    ctx.report(decl_error(name, &text, e, src, d.span, d.span));
                    None
                }
            }
        }
        None => {
            ctx.report(
                Diagnostic::error(
                    "undefined-variable",
                    src,
                    d.span,
                    format!("`{value}` refers to a custom property that isn't defined here"),
                )
                .with_help(
                    "define it on this element or an ancestor (`:root { --name: value }`), or give var() a fallback",
                ),
            );
            None
        }
    }
}

/// `value` with every `var(--name, fallback)` replaced; `None` if one is undefined and has no fallback.
pub(crate) fn substitute(value: &str, style: &ComputedStyle, depth: u32) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let toks = tokenize(value);
    let mut out = String::with_capacity(value.len());
    let mut last = 0usize;
    let mut i = 0;
    while i < toks.len() {
        if let Tok::Function(f) = toks[i].tok
            && f.eq_ignore_ascii_case("var")
        {
            // Find the matching `)`.
            let mut depth_p = 0;
            let mut close = None;
            for (k, t) in toks.iter().enumerate().skip(i + 1) {
                match t.tok {
                    Tok::Function(_) | Tok::LParen => depth_p += 1,
                    Tok::RParen if depth_p == 0 => {
                        close = Some(k);
                        break;
                    }
                    Tok::RParen => depth_p -= 1,
                    _ => {}
                }
            }
            let close = close?;
            let inner = &toks[i + 1..close];
            let name = inner.iter().find_map(|t| match t.tok {
                Tok::Ident(n) if n.starts_with("--") => Some(n),
                _ => None,
            })?;
            let fallback = inner.iter().position(|t| t.tok == Tok::Comma).map(|c| {
                let from = inner.get(c + 1).map_or(toks[close].span.start, |t| t.span.start) as usize;
                value[from..toks[close].span.start as usize].trim().to_string()
            });
            let replacement = match style.custom_property(name) {
                Some(v) => substitute(v, style, depth + 1)?,
                None => substitute(&fallback?, style, depth + 1)?,
            };
            out.push_str(&value[last..toks[i].span.start as usize]);
            out.push_str(&replacement);
            last = toks[close].span.end as usize;
            i = close + 1;
            continue;
        }
        i += 1;
    }
    out.push_str(&value[last..]);
    Some(out)
}

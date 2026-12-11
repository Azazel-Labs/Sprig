use super::*;
use crate::token::tokenize;
use sprig_dom::{SourceId, parse as markup};

fn selectors(src: &str, atoms: &mut Atoms) -> Vec<Selector> {
    parse_list(&tokenize(src), atoms).unwrap()
}

#[test]
fn specificity_uses_the_largest_argument_and_where_adds_none() {
    let mut atoms = Atoms::default();
    for (src, want) in [
        (":is(.a, #b)", 1 << 20),
        (":not(div.a, span)", (1 << 10) | 1),
        ("p:where(#a, .b)", 1),
        (".x:not(:where(#a), :is(span, .b))", 2 << 10),
        (":is(#a, .b):not(#c)::before", (2 << 20) | 1),
        (":is(.a, #b:unknown)", 1 << 10),
    ] {
        assert_eq!(selectors(src, &mut atoms)[0].specificity, want, "{src}");
    }
    assert_eq!(selectors(":is(.a, :not(.b, .c)), p", &mut atoms).len(), 2);
    assert_eq!(selectors("[data-k=',']:not(.a, .b), p", &mut atoms).len(), 2);
}

#[test]
fn logical_arguments_match_the_same_element_including_nested_states() {
    let mut atoms = Atoms::default();
    let mut m = markup(
        SourceId(0),
        "<ul><li id='a' class='x'>a</li><li id='b' class='x y' disabled=''>b</li><li id='c'>c</li></ul>",
        &mut atoms,
    );
    let lis: Vec<_> = m
        .tree
        .descendants(m.tree.root())
        .filter(|&n| m.tree.element(n).is_some_and(|e| atoms.name(e.tag) == "li"))
        .collect();
    m.tree
        .get_mut(lis[1])
        .unwrap()
        .users
        .set(ElementState::FOCUS, 0b10, true);
    let ma = MatchAtoms::new(&mut atoms);
    for (src, want) in [
        ("li:not(.y[disabled])", [true, false, true]),
        ("li:is(.x:not(.y), #c)", [true, false, true]),
        ("li:where(.y, :last-child)", [false, true, true]),
        ("li:not(:is(.x, :last-child))", [false, false, false]),
        ("li:is(:focus-by(2), :not(.x))", [false, true, true]),
        ("li:not(#a#b)", [true, true, true]),
        ("li:is(#b#b)", [false, true, false]),
        ("li:is()", [false, false, false]),
        ("li:where()", [false, false, false]),
    ] {
        let s = selectors(src, &mut atoms);
        let got: Vec<_> = lis.iter().map(|&n| matches(&s[0], &m.tree, n, &ma)).collect();
        assert_eq!(got, want, "{src}");
    }
}

#[test]
fn forgiving_functions_report_discarded_arguments_and_not_is_strict() {
    let mut atoms = Atoms::default();
    let mut warnings = Vec::new();
    let parsed = parse_list_reported(
        &tokenize(":is(.good, :unknown, div > p, ::before)"),
        &mut atoms,
        &mut warnings,
    )
    .unwrap();
    assert_eq!(warnings.len(), 3);
    assert_eq!(parsed[0].specificity, 1 << 10);
    for src in [
        ":not()",
        ":not(.a,)",
        ":not(:unknown)",
        ":not(.a, div > p)",
        ":not(::before)",
        ":is(.a",
        ":where(.a) + p",
    ] {
        assert!(parse_list(&tokenize(src), &mut atoms).is_err(), "{src}");
    }
    warnings.clear();
    parse_list_reported(&tokenize(":where()"), &mut atoms, &mut warnings).unwrap();
    assert!(warnings.is_empty());
    let deep = format!("{}a{}", ":not(".repeat(100), ")".repeat(100));
    assert!(
        parse_list(&tokenize(&deep), &mut atoms)
            .unwrap_err()
            .message
            .contains("32")
    );
}

#[test]
fn indexed_keys_cover_every_possible_match_without_indexing_negation() {
    let mut atoms = Atoms::default();
    let s = selectors(":is(.a, :where(#b, div))", &mut atoms);
    let mut keys = Vec::new();
    assert!(s[0].subject().candidate_keys(&mut keys));
    assert_eq!(keys.len(), 3);
    for src in [":not(.a)", ":is(.a, *)", ":where(.a, :not(.b))"] {
        keys.clear();
        assert!(
            !selectors(src, &mut atoms)[0].subject().candidate_keys(&mut keys),
            "{src}"
        );
    }
}

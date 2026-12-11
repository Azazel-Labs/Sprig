use super::*;

#[test]
fn functional_specificity_and_bucket_unions_cascade_once() {
    let mut d = doc(
        "<div id='parent'><span id='x' class='a b'>x</span><span id='y'>y</span></div>",
        r"
        span { color:green; width:20px }
        :where(#x) { color:red }
        :is(.a, #unused) { color:blue }
        .a.b { color:red }
        :is(.a, .b) { padding:2px }
        :not(.missing) { height:10px }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    assert_eq!(d.by_id("x").color, Color::from_hex(0x0000ff));
    assert_eq!(d.by_id("y").color, Color::from_hex(0x008000));
    assert_eq!(d.by_id("x").padding, [Length::Px(2.0); 4]);
    assert_eq!(d.by_id("y").height, Size::Length(Length::Px(10.0)));
    assert_same_as_unshared(&mut d);
}

#[test]
fn nested_ancestor_dependencies_rematch_children_when_only_matching_changes() {
    let mut d = doc(
        "<div id='p'><span id='c'></span></div>",
        r"
        span { color:blue }
        :not(:is(.off, [disabled])) > span { color:red }
        :where(#other:hover, :nth-child(2)) span { width:40px }
    ",
    );
    assert!(d.diags.is_empty(), "{:?}", d.diags);
    assert_eq!(d.by_id("c").color, Color::from_hex(0xff0000));
    assert!(d.index.affects_descendants(Feature::Class(d.atoms.get("off").unwrap())));
    assert!(
        d.index
            .affects_descendants(Feature::Attr(d.atoms.get("disabled").unwrap()))
    );
    assert!(d.index.affects_descendants(Feature::Id(d.atoms.get("other").unwrap())));
    assert!(d.index.affects_descendants(Feature::State));
    assert!(d.index.positional());
    assert!(d.index.positional_ancestors());
    d.add_class("p", "off");
    assert_eq!(d.by_id("c").color, Color::from_hex(0x0000ff));
    assert_same_as_unshared(&mut d);
}

#[test]
fn forgiving_branches_are_reported_without_dropping_valid_rules() {
    let d = doc(
        "<div id='x' class='ok'></div>",
        ":is(.ok, :unknown) { color:red } :not(.ok, :unknown) { color:blue }",
    );
    assert_eq!(d.by_id("x").color, Color::from_hex(0xff0000));
    assert_eq!(d.diags.iter().filter(|d| d.code == "discarded-selector").count(), 1);
    assert_eq!(d.diags.iter().filter(|d| d.code == "unsupported-selector").count(), 1);
}

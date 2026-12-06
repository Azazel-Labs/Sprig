//! Every case `passing.txt` lists still passes: a change that moves a box away from where Chrome puts it fails
//! here. `cargo run -p sprig-conform --release -- --bless` lists the cases that pass now.

#[test]
fn every_case_listed_as_passing_still_passes() {
    let home = sprig_conform::home();
    let listed = sprig_conform::passing_list(&home);
    let cases = sprig_conform::load(&home).expect("the expectations load");
    assert!(cases.len() > 6000, "only {} cases loaded", cases.len());
    let names: std::collections::HashSet<String> = listed.iter().cloned().collect();
    // Only the listed cases need to run.
    let cases: Vec<_> = cases.into_iter().filter(|c| names.contains(&c.name())).collect();
    assert_eq!(
        cases.len(),
        listed.len(),
        "passing.txt lists cases the suite doesn't have"
    );
    let font = sprig_conform::ahem(&home).expect("the font loads");
    let results = sprig_conform::run(&home, &cases, &font).expect("the pages load");
    let lost = sprig_conform::regressions(&listed, &cases, &results);
    assert!(
        lost.is_empty(),
        "{} cases in passing.txt don't pass now, such as:\n  {}",
        lost.len(),
        lost.iter().take(20).cloned().collect::<Vec<_>>().join("\n  ")
    );
}

use super::*;

fn editor() -> DockLayout {
    DockLayout::new(Dock::h(
        0.25,
        Dock::stack(["Hierarchy"]),
        Dock::v(0.7, Dock::stack(["Scene", "Game"]), Dock::stack(["Log", "Stats"])),
    ))
}

#[test]
fn a_tab_joins_a_stack_or_splits_it_on_the_side_it_is_dropped() {
    let mut l = editor();
    assert!(l.dock("Stats", "Hierarchy", DropZone::Center));
    assert_eq!(l.to_string(), "h0.25([Hierarchy|*Stats],v0.7([Scene|Game],[Log]))");
    assert!(l.dock("Game", "Hierarchy", DropZone::Bottom));
    assert_eq!(
        l.to_string(),
        "h0.25(v0.5([Hierarchy|*Stats],[Game]),v0.7([Scene],[Log]))"
    );
    assert!(l.dock("Hierarchy", "Scene", DropZone::Left));
    assert_eq!(
        l.to_string(),
        "h0.25(v0.5([Stats],[Game]),v0.7(h0.5([Hierarchy],[Scene]),[Log]))"
    );
    // A stack's last panel moved away takes its split with it.
    assert!(l.dock("Log", "Hierarchy", DropZone::Top));
    assert_eq!(
        l.to_string(),
        "h0.25(v0.5([Stats],[Game]),h0.5(v0.5([Log],[Hierarchy]),[Scene]))"
    );
}

#[test]
fn a_tab_splits_its_own_stack() {
    let mut l = editor();
    assert!(l.dock("Game", "Scene", DropZone::Right));
    assert_eq!(
        l.to_string(),
        "h0.25([Hierarchy],v0.7(h0.5([Scene],[Game]),[Log|Stats]))"
    );
    // Dropped on its own stack's middle, it stays where it is, shown.
    let mut l = editor();
    assert!(l.dock("Game", "Scene", DropZone::Center));
    assert_eq!(l.to_string(), "h0.25([Hierarchy],v0.7([Scene|*Game],[Log|Stats]))");
}

#[test]
fn a_tab_moves_along_its_strip_or_into_another_at_a_place() {
    let mut l: DockLayout = "h0.5([a|b|c],[d|e])".parse().unwrap();
    assert!(l.dock_at("a", "b", 2));
    assert_eq!(l.to_string(), "h0.5([b|c|*a],[d|e])");
    assert!(l.dock_at("a", "a", 0));
    assert_eq!(l.to_string(), "h0.5([a|b|c],[d|e])");
    // Where it is already, nothing moves.
    assert!(!l.dock_at("b", "a", 1));
    assert!(l.dock_at("b", "c", 7));
    assert_eq!(l.to_string(), "h0.5([a|c|*b],[d|e])");
    let mut l: DockLayout = "h0.5([a|b],[d|e])".parse().unwrap();
    assert!(l.dock_at("a", "e", 1));
    assert_eq!(l.to_string(), "h0.5([b],[d|*a|e])");
    // The last of a stack moved into another takes its split with it.
    assert!(l.dock_at("b", "d", 0));
    assert_eq!(l.to_string(), "[b|d|a|e]");
    assert!(!l.dock_at("b", "x", 0));
    let mut alone: DockLayout = "[a]".parse().unwrap();
    assert!(!alone.dock_at("a", "a", 0));
}

#[test]
fn what_cannot_dock_changes_nothing() {
    let mut l = editor();
    assert!(!l.dock("Scene", "Scene", DropZone::Left));
    assert!(!l.dock("Scene", "Inspector", DropZone::Left));
    assert_eq!(l, editor());
    // A panel that isn't docked is added.
    assert!(l.dock("Inspector", "Hierarchy", DropZone::Bottom));
    assert!(l.contains("Inspector"));
}

#[test]
fn closing_and_choosing_panels() {
    let mut l = editor();
    assert!(l.select("Stats"));
    assert!(l.remove("Scene"));
    assert!(l.remove("Game"));
    assert_eq!(l.to_string(), "h0.25([Hierarchy],[Log|*Stats])");
    assert!(l.remove("Stats"));
    assert!(l.remove("Log"));
    assert!(l.remove("Hierarchy"));
    assert!(!l.remove("Hierarchy"));
    assert_eq!(l.to_string(), "[]");
    l.add("Scene");
    l.add("Scene");
    assert_eq!(l.panels(), ["Scene"]);
}

#[test]
fn a_saved_layout_reads_back_and_bad_ones_are_errors() {
    let mut l = editor();
    l.select("Game");
    l.dock("we[i]rd|*\\", "Log", DropZone::Right);
    let saved = l.to_string();
    assert_eq!(saved.parse(), Ok(l));
    for (bad, at) in [
        ("", "expected `[` (a stack), `h` or `v` (a split)"),
        ("[a|]", "a panel needs a name"),
        ("[a", "expected `]`"),
        ("h2([a],[b])", "a split's fraction is from 0 to 1"),
        ("h0.5([a][b])", "expected `,`"),
        ("h0.5([a],[a])", "a panel is docked twice"),
        ("[a]x", "more after the layout"),
    ] {
        assert_eq!(bad.parse::<DockLayout>().unwrap_err().what, at, "{bad}");
    }
    let deep = "h0.5(".repeat(100);
    assert_eq!(deep.parse::<DockLayout>().unwrap_err().what, "splits nested too deep");
}

#[test]
fn a_drop_near_an_edge_goes_beside_and_the_middle_joins() {
    assert_eq!(DropZone::at(0.5, 0.5), DropZone::Center);
    assert_eq!(DropZone::at(0.1, 0.5), DropZone::Left);
    assert_eq!(DropZone::at(0.9, 0.2), DropZone::Right);
    assert_eq!(DropZone::at(0.5, 0.05), DropZone::Top);
    assert_eq!(DropZone::at(0.4, 0.8), DropZone::Bottom);
}

#[test]
fn panels_float_in_windows_of_their_own_and_dock_back() {
    let mut l = editor();
    l.float("Log", 40.0, 30.0, 320.0, 240.0);
    assert_eq!(
        l.to_string(),
        "h0.25([Hierarchy],v0.7([Scene|Game],[Stats]));f40,30,320,240[Log]"
    );
    // Floated panels are counted after the docked ones.
    assert_eq!(l.panels(), ["Hierarchy", "Scene", "Game", "Stats", "Log"]);
    assert_eq!(l.panel(4), Some("Log"));
    // A panel docks into a floating window as into a stack in the dock.
    assert!(l.dock("Stats", "Log", DropZone::Center));
    assert_eq!(
        l.to_string(),
        "h0.25([Hierarchy],[Scene|Game]);f40,30,320,240[Log|*Stats]"
    );
    l.float("Hierarchy", -20.0, 5.5, 10.0, 10.0);
    assert_eq!(l.floating()[1].w, FLOAT_MIN.0);
    assert!(l.raise(0));
    assert!(!l.raise(1));
    assert_eq!(
        l.floating()[1].dock,
        Dock::Stack {
            panels: vec!["Log".into(), "Stats".into()],
            current: 1,
            group: None,
        }
    );
    let saved = l.to_string();
    assert_eq!(saved.parse(), Ok(l.clone()));
    // Docked back, a floating window left empty goes.
    assert!(l.dock("Hierarchy", "Scene", DropZone::Left));
    assert!(l.dock_at("Log", "Scene", 0));
    assert!(l.dock_at("Stats", "Scene", 9));
    assert_eq!(l.to_string(), "h0.5([Hierarchy],[Log|Scene|Game|*Stats])");
    assert!(l.floating().is_empty());
}

#[test]
fn with_every_panel_floating_one_docks_alone() {
    let mut l: DockLayout = "[a|b]".parse().unwrap();
    assert!(!l.dock_alone("b"));
    l.float("a", 0.0, 0.0, 200.0, 200.0);
    l.float("b", 10.0, 0.0, 200.0, 200.0);
    assert_eq!(l.to_string(), "[];f0,0,200,200[a];f10,0,200,200[b]");
    assert!(l.dock_alone("b"));
    assert_eq!(l.to_string(), "[b];f0,0,200,200[a]");
    assert!(l.remove("a"));
    assert_eq!(l.to_string(), "[b]");
    for (bad, at) in [
        ("[a];g1,2,3,4[b]", "expected `f` (a floating window)"),
        ("[a];f1,2,3[b]", "expected `,`"),
        ("[a];fx,2,3,4[b]", "expected a number"),
        ("[a];f1,2,300,400[]", "a floating window needs a panel"),
        ("[a];f1,2,300,400[a]", "a panel is docked twice"),
    ] {
        assert_eq!(bad.parse::<DockLayout>().unwrap_err().what, at, "{bad}");
    }
}

#[test]
fn a_panel_named_twice_is_kept_where_it_is_first() {
    let l = DockLayout::new(Dock::h(0.5, Dock::stack(["a", "b"]), Dock::stack(["a"])));
    assert_eq!(l.to_string(), "[a|b]");
}

#[test]
fn panels_go_only_in_stacks_of_their_groups() {
    let tools = PanelOptions::new().group("tools");
    let mut l = DockLayout::new(Dock::h(
        0.25,
        Dock::stack_in("tools", ["Hierarchy", "Assets"]),
        Dock::stack_in("docs", ["main.rs", "lib.rs"]),
    ))
    .with_options("Hierarchy", tools.clone())
    .with_options("Assets", tools)
    .with_defaults(PanelOptions::new().group("docs"));
    let before = l.clone();
    // A tool doesn't join the documents, and a document doesn't join the tools: false, nothing moved.
    assert!(!l.dock("Assets", "main.rs", DropZone::Center));
    assert!(!l.dock_at("Assets", "main.rs", 0));
    assert!(!l.dock("lib.rs", "Hierarchy", DropZone::Center));
    assert_eq!(l, before);
    // Splitting its own group's stack makes another stack in that group.
    assert!(l.dock("Assets", "Hierarchy", DropZone::Bottom));
    assert_eq!(
        l.to_string(),
        "h0.25(v0.5(#tools[Hierarchy],#tools[Assets]),#docs[main.rs|lib.rs])"
    );
    // Floated, it keeps its group, and takes no document.
    assert!(l.float("Assets", 10.0, 10.0, 200.0, 150.0));
    assert!(!l.dock("main.rs", "Assets", DropZone::Center));
    assert!(l.dock_back("Assets"));
    assert_eq!(l.to_string(), "h0.25(#tools[Hierarchy|*Assets],#docs[main.rs|lib.rs])");
    let saved = l.to_string();
    let mut read: DockLayout = saved.parse().unwrap();
    assert_eq!(read.to_string(), saved);
    assert_eq!(read.stack_holding("Hierarchy").unwrap().group(), Some("tools"));
    // A new panel goes in the first stack that takes it.
    read.set_defaults(PanelOptions::new().group("docs"));
    assert!(read.add("main2.rs"));
    assert_eq!(read.stack_holding("main2.rs").unwrap().group(), Some("docs"));
}

#[test]
fn a_refused_drop_target_is_no_target() {
    let mut l: DockLayout = "h0.5(#tools[a],#docs[b|c])".parse().unwrap();
    l.set_options("a", PanelOptions::new().group("tools").floatable(false));
    l.set_options("b", PanelOptions::new().group("docs").reorderable(false));
    l.set_options("c", PanelOptions::new().movable(false));
    let stacks = [stack_at(0, 1), stack_at(1, 2)];
    // `a` can't join the documents, nor float; `b` can't move along its strip; `c` can't leave its stack.
    let floated = DockDrop::Float {
        x: 0.0,
        y: 0.0,
        w: 200.0,
        h: 200.0,
    };
    assert!(!l.clone().drop_at(&stacks, 0, DockDrop::Zone(1, DropZone::Center)));
    assert!(!l.clone().drop_at(&stacks, 0, floated));
    assert!(!l.clone().drop_at(&stacks, 1, DockDrop::Tab(1, 1, 0.0)));
    assert!(!l.clone().drop_at(&stacks, 2, DockDrop::Zone(0, DropZone::Center)));
    assert!(!l.clone().drop_at(&stacks, 2, floated));
    // `b` can still float, and `c` (in any group) along its strip.
    assert!(l.clone().drop_at(&stacks, 1, floated));
    assert!(l.drop_at(&stacks, 2, DockDrop::Tab(1, 0, 0.0)));
    assert_eq!(l.to_string(), "h0.5(#tools[a],#docs[c|b])");
}

/// A stack as drawn, for drops that don't look at the page.
fn stack_at(first: usize, len: usize) -> StackAt {
    StackAt {
        node: sprig_document::NodeId::from_bits(1 << 32).unwrap(),
        tabs: sprig_document::NodeId::from_bits(1 << 32).unwrap(),
        hint: sprig_document::NodeId::from_bits(1 << 32).unwrap(),
        first,
        len,
    }
}

#[test]
fn a_locked_layout_keeps_its_arrangement() {
    let mut l = editor().with_defaults(PanelOptions::new().closable(true).auto_hide(true));
    l.set_locked(true);
    let before = l.clone();
    assert!(!l.dock("Log", "Scene", DropZone::Left));
    assert!(!l.dock_at("Game", "Scene", 0));
    assert!(!l.float("Log", 0.0, 0.0, 200.0, 200.0));
    assert!(!l.close("Log"));
    assert!(l.close_all("Log").is_empty());
    assert!(!l.unpin("Hierarchy", Side::Left, 200.0));
    assert_eq!(l, before);
    // Tabs still show their panels, and every action in a tab's menu is there but can't be chosen.
    assert!(l.select("Game"));
    assert!(l.tab_actions("Log").iter().all(|&(_, _, can)| !can));
    l.set_locked(false);
    assert!(l.dock("Log", "Scene", DropZone::Left));
}

#[test]
fn closing_skips_panels_that_are_not_closable() {
    let closable = PanelOptions::new().closable(true);
    let mut l: DockLayout = "h0.3([x],[a|b|c|d|e])".parse().unwrap();
    l.set_defaults(closable);
    l.set_options("b", PanelOptions::new());
    l.set_options("d", PanelOptions::new());
    assert!(!l.close("b"));
    assert_eq!(l.to_close("c", CloseScope::Left), ["a"]);
    assert_eq!(l.close_right("c"), ["e"]);
    assert_eq!(l.close_left("c"), ["a"]);
    assert_eq!(l.to_string(), "h0.3([x],[b|c|d])");
    // The app may keep some (unsaved work): those it keeps stay.
    let mut asked = Vec::new();
    let closed = l.clone().close_with("b", CloseScope::All, |p| {
        asked.push(p.to_owned());
        p != "c"
    });
    assert_eq!(asked, ["c"]);
    assert!(closed.is_empty());
    assert_eq!(l.close_others("b"), ["c"]);
    assert_eq!(l.close_all("b"), Vec::<String>::new());
    assert_eq!(l.to_string(), "h0.3([x],[b|d])");
    assert!(l.close("x"));
    assert_eq!(l.to_string(), "[b|d]");
    // A panel that isn't closable has no Close in its menu; the close-alls are there, but can't be chosen with
    // nothing to close.
    let actions = l.tab_actions("b");
    assert!(!actions.iter().any(|a| a.0 == TabAction::Close(CloseScope::This)));
    assert!(actions.contains(&(TabAction::Close(CloseScope::All), "Close all", false)));
    assert!(actions.contains(&(TabAction::Float, "Float", true)));
    assert!(!actions.iter().any(|a| a.0 == TabAction::AutoHide));
    l.hide_tab_action(TabAction::Float, true);
    assert!(!l.tab_actions("b").iter().any(|a| a.0 == TabAction::Float));
}

#[test]
fn a_stack_hides_to_the_side_and_pins_back_where_it_was() {
    let mut l = editor().with_defaults(PanelOptions::new().auto_hide(true));
    l.set_options("Scene", PanelOptions::new());
    // The scene's stack has a panel that can't hide, so the stack can't.
    assert!(!l.may_hide("Game"));
    assert!(!l.unpin("Game", Side::Right, 300.0));
    assert!(l.unpin("Hierarchy", Side::Left, 240.0));
    assert_eq!(
        l.to_string(),
        "v0.7([Scene|Game],[Log|Stats]);cl240,l0.25[Hierarchy][Scene|Game|Log|Stats]"
    );
    assert_eq!(l.panels(), ["Scene", "Game", "Log", "Stats", "Hierarchy"]);
    assert!(l.unpin("Stats", Side::Bottom, 180.0));
    assert_eq!(
        l.to_string(),
        "[Scene|Game];cl240,l0.25[Hierarchy][Scene|Game|Log|Stats];cb180,b0.3[Log|Stats][Scene|Game]"
    );
    let saved = l.to_string();
    assert_eq!(saved.parse::<DockLayout>().unwrap().to_string(), saved);
    // A hidden panel's menu pins it; its stack can't take another panel while hidden.
    assert!(l.tab_actions("Log").contains(&(TabAction::AutoHide, "Pin", true)));
    assert!(!l.dock("Scene", "Log", DropZone::Center));
    // Pinned back, each goes where it was, at its old share.
    assert!(l.pin("Hierarchy"));
    assert_eq!(
        l.to_string(),
        "h0.25([Hierarchy],[Scene|Game]);cb180,b0.3[Log|Stats][Scene|Game]"
    );
    assert!(l.pin("Log"));
    assert_eq!(l.to_string(), "h0.25([Hierarchy],v0.7([Scene|Game],[Log|Stats]))");
    assert!(!l.pin("Log"));
    // The last docked stack hides too, and pins back into the empty dock.
    let mut alone: DockLayout = "[a]".parse().unwrap();
    alone.set_defaults(PanelOptions::new().auto_hide(true));
    assert!(alone.unpin("a", Side::Right, 200.0));
    assert_eq!(alone.to_string(), "[];cr200,c1[a][]");
    assert!(alone.pin("a"));
    assert_eq!(alone.to_string(), "[a]");
    for (bad, at) in [
        ("[a];cx200,c1[b][]", "expected a side (`l`, `r`, `t` or `b`)"),
        ("[a];cl200,q1[b][]", "expected a zone (`c`, `l`, `r`, `t` or `b`)"),
        ("[a];cl200,c1[][]", "a hidden stack needs a panel"),
        ("[a];cl200,c1[a][]", "a panel is docked twice"),
        ("#[a]", "a group needs a name"),
    ] {
        assert_eq!(bad.parse::<DockLayout>().unwrap_err().what, at, "{bad}");
    }
}

#[test]
fn a_hidden_side_is_the_one_its_stack_touches() {
    let dock = sprig_document::Rect::new(0.0, 0.0, 800.0, 600.0);
    let at = |x, y, w, h| Side::nearest(sprig_document::Rect::new(x, y, w, h), dock);
    assert_eq!(at(0.0, 0.0, 200.0, 600.0), Side::Left);
    assert_eq!(at(600.0, 0.0, 200.0, 600.0), Side::Right);
    assert_eq!(at(200.0, 400.0, 400.0, 200.0), Side::Bottom);
    assert_eq!(at(200.0, 0.0, 400.0, 200.0), Side::Top);
}

//! The components of tool and editor UIs: number fields dragged to scrub them, pickers, menus, tabs, split panes,
//! property grids, tree views, toolbars and the rest. They're components like the others: [`crate::Kit`] puts
//! them, and [`crate::THEME`] styles them.

use crate::{Component, NONE, Parts, SELF};

/// A switch: a button drawn as a sliding thumb, on with the class `on`.
pub const TOGGLE: Component = Component {
    name: "toggle",
    markup: concat!(
        r#"<button class="sp-toggle"><span class="sp-switch"><span class="sp-thumb"></span></span>"#,
        r#"<span class="sp-label">_</span></button>"#
    ),
    parts: Parts {
        label: Some(&[1, 0]),
        ..NONE
    },
};

/// A number dragged sideways to scrub it, and clicked to type it: a button showing the value (its handle) and a
/// text field (its body) shown instead with the class `editing`. One of a vector's fields has the class `x`, `y`,
/// `z` or `w`, which shows its axis' color (its icon).
pub const DRAG: Component = Component {
    name: "drag",
    markup: concat!(
        r#"<div class="sp-drag"><button class="sp-num"><span class="sp-axis"></span><span class="sp-value">_</span>"#,
        r#"</button><input class="sp-input sp-edit"><span class="sp-label">_</span></div>"#
    ),
    parts: Parts {
        label: Some(&[2, 0]),
        body: Some(&[1]),
        value: Some(&[0, 1, 0]),
        handle: Some(&[0]),
        icon: Some(&[0, 0]),
        ..NONE
    },
};

/// A numeric text field with increment/decrement buttons. [`crate::SpinControl`] supplies its behavior.
pub const SPIN: Component = Component {
    name: "spin",
    markup: concat!(
        r#"<div class="sp-spin" navkeys="app"><div class="sp-spin-control"><input class="sp-input"><div class="sp-spin-buttons">"#,
        r#"<button class="sp-spin-up">▲</button><button class="sp-spin-down">▼</button></div></div>"#,
        r#"<span class="sp-label">_</span></div>"#
    ),
    parts: Parts {
        label: Some(&[1, 0]),
        body: Some(&[0, 0]),
        handle: Some(&[0, 1]),
        ..NONE
    },
};

/// A vector: its fields (each a [`DRAG`]) side by side in its body, and a label.
pub const VEC: Component = Component {
    name: "vec",
    markup: r#"<div class="sp-vec"><div class="sp-vec-fields"></div><span class="sp-label">_</span></div>"#,
    parts: Parts {
        label: Some(&[1, 0]),
        body: Some(&[0]),
        ..NONE
    },
};

/// A pick from a list: a button showing the choice (its handle), and a popup of the choices (its body), shown with
/// the class `open` on the popup.
pub const COMBO: Component = Component {
    name: "combo",
    markup: concat!(
        r#"<div class="sp-combo"><button class="sp-pick"><span class="sp-value">_</span><span class="sp-caret"></span>"#,
        r#"</button><div class="sp-popup"></div><span class="sp-label">_</span></div>"#
    ),
    parts: Parts {
        label: Some(&[2, 0]),
        body: Some(&[1]),
        value: Some(&[0, 0, 0]),
        handle: Some(&[0]),
        ..NONE
    },
};

/// One choice of a [`COMBO`] or a list: chosen with the class `on`.
pub const OPTION: Component = Component {
    name: "option",
    markup: r#"<button class="sp-option"><span class="sp-mark"></span><span class="sp-label">_</span></button>"#,
    parts: Parts {
        label: Some(&[1, 0]),
        ..NONE
    },
};

/// A search or filter box: its body is the `input`.
pub const SEARCH: Component = Component {
    name: "search",
    markup: r#"<div class="sp-search"><span class="sp-search-icon"></span><input class="sp-input" placeholder="Search"></div>"#,
    parts: Parts {
        body: Some(&[1]),
        ..NONE
    },
};

/// A box over the page, placed with a translate (it's `position: fixed`) and shown with the class `open`: a context
/// menu, a picker's list.
pub const POPUP: Component = Component {
    name: "popup",
    markup: r#"<div class="sp-popup"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A menu bar: its menus side by side.
pub const MENU_BAR: Component = Component {
    name: "menu bar",
    markup: r#"<nav class="sp-menubar" navkeys="app"></nav>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A menu: a header that opens it (its handle) and a popup of its items (its body), shown with the class `open` on
/// the menu. In another menu's popup, it's a submenu.
pub const MENU: Component = Component {
    name: "menu",
    markup: concat!(
        r#"<div class="sp-menu" navkeys="app"><button class="sp-menu-head"><span class="sp-label">_</span><span class="sp-more"></span>"#,
        r#"</button><div class="sp-popup"></div></div>"#
    ),
    parts: Parts {
        label: Some(&[0, 0, 0]),
        body: Some(&[1]),
        handle: Some(&[0]),
        ..NONE
    },
};

/// A menu's item: a mark (shown with the class `on`), its label, and its shortcut's text (its value).
pub const MENU_ITEM: Component = Component {
    name: "menu item",
    markup: concat!(
        r#"<button class="sp-mitem" tabindex="-1"><span class="sp-mark"></span><span class="sp-label">_</span>"#,
        r#"<span class="sp-keys">_</span></button>"#
    ),
    parts: Parts {
        label: Some(&[1, 0]),
        value: Some(&[2, 0]),
        ..NONE
    },
};

/// A strip of tabs.
pub const TABS: Component = Component {
    name: "tabs",
    markup: r#"<div class="sp-tabs"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A tab: the chosen one has the class `on`.
pub const TAB: Component = Component {
    name: "tab",
    markup: r#"<button class="sp-tab">_</button>"#,
    parts: Parts {
        label: Some(&[0]),
        ..NONE
    },
};

/// Two panes and the bar between them, side by side (or one over the other with the class `v`): a [`PANE`], a
/// [`SPLITTER`] and a [`PANE`] go in it.
pub const SPLIT: Component = Component {
    name: "split",
    markup: r#"<div class="sp-split"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A pane of a [`SPLIT`]: the first has the class `first` and its size as its `flex-basis`; the second has the
/// class `second` and takes the rest.
pub const PANE: Component = Component {
    name: "pane",
    markup: r#"<div class="sp-pane"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// The bar between a [`SPLIT`]'s panes, dragged to share the room out: the class `held` while it's dragged.
pub const SPLITTER: Component = Component {
    name: "splitter",
    markup: r#"<div class="sp-splitter"></div>"#,
    parts: Parts {
        handle: Some(SELF),
        ..NONE
    },
};

/// Docked panels ([`crate::dock::DockLayout`]): [`SPLIT`]s and [`DOCK_STACK`]s fill it, [`DOCK_FLOAT`]s float over
/// them, and its [`DOCK_GHOST`] follows a dragged tab.
pub const DOCK: Component = Component {
    name: "dock",
    markup: r#"<div class="sp-dock"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A stack of docked panels: a [`TABS`] strip of [`DOCK_TAB`]s, the shown panel's [`DOCK_BODY`] and the
/// [`DOCK_HINT`] of where a tab dragged over it would go.
pub const DOCK_STACK: Component = Component {
    name: "dock stack",
    markup: r#"<section class="sp-dock-stack"></section>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A docked panel's tab: chosen with a click, dragged to another stack by its handle (itself). The shown one has
/// the class `on`, and the one being dragged `dragging`.
pub const DOCK_TAB: Component = Component {
    name: "dock tab",
    markup: r#"<button class="sp-tab sp-dock-tab">_</button>"#,
    parts: Parts {
        label: Some(&[0]),
        body: Some(SELF),
        handle: Some(SELF),
        ..NONE
    },
};

/// What a docked panel shows: it scrolls.
pub const DOCK_BODY: Component = Component {
    name: "dock body",
    markup: r#"<div class="sp-dock-body"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// Where a tab dragged over a [`DOCK_STACK`] would go, drawn over it while it would: the class `on` and the
/// [`crate::dock::DropZone`]'s class (`center`, `left`, `right`, `top`, `bottom`), or `tab` for a bar between two
/// tabs, moved across by its translate.
pub const DOCK_HINT: Component = Component {
    name: "dock hint",
    markup: r#"<div class="sp-dock-hint"></div>"#,
    parts: NONE,
};

/// A floating window of docked panels ([`crate::dock::Floating`]), over the dock: placed and sized by its style.
/// Its [`DOCK_FLOAT_BAR`] goes first, what's docked in it (a [`DOCK_STACK`] or a [`SPLIT`]) next, and its
/// [`RESIZE_EDGE`]s last, one for each [`crate::Edge`].
pub const DOCK_FLOAT: Component = Component {
    name: "dock float",
    markup: r#"<div class="sp-dock-float"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// The bar a [`DOCK_FLOAT`] is moved by: dragged, it moves its window. The class `held` while it's dragged.
pub const DOCK_FLOAT_BAR: Component = Component {
    name: "dock float bar",
    markup: r#"<div class="sp-dock-float-bar"></div>"#,
    parts: Parts {
        handle: Some(SELF),
        ..NONE
    },
};

/// One of the edges or corners a window (a [`DOCK_FLOAT`], or any box positioned to hold it) is sized by, with the
/// class of its [`crate::Edge`] (`n`, `se`...), which places it and gives it its cursor: dragged, it sizes its
/// window ([`crate::resize_rect`]). The class `held` while it's dragged.
pub const RESIZE_EDGE: Component = Component {
    name: "resize edge",
    markup: r#"<div class="sp-edge"></div>"#,
    parts: Parts {
        handle: Some(SELF),
        ..NONE
    },
};

/// The tab being dragged, following the pointer: the class `on` while there's one, moved by its translate, and
/// `float` while letting it go would float it.
pub const DOCK_GHOST: Component = Component {
    name: "dock ghost",
    markup: r#"<div class="sp-dock-ghost">_</div>"#,
    parts: Parts {
        label: Some(&[0]),
        ..NONE
    },
};

/// The close button of a closable panel's tab ([`crate::dock::PanelOptions::closable`]), last in its
/// [`DOCK_TAB`]: its press closes the panel.
pub const DOCK_CLOSE: Component = Component {
    name: "dock close",
    markup: concat!(
        r#"<span class="sp-dock-close" title="Close"><svg viewBox="0 0 16 16">"#,
        r#"<path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/></svg></span>"#
    ),
    parts: Parts {
        handle: Some(SELF),
        ..NONE
    },
};

/// The pin of a [`DOCK_STACK`] whose panels may hide to the dock's side, at the end of its tab strip, or of a
/// [`DOCK_FLYOUT_BAR`]: its click hides the stack ([`crate::dock::DockLayout::unpin`]) or pins it back. The
/// class `on` while pinned (docked), drawn upright; hidden, it's drawn on its side.
pub const DOCK_PIN: Component = Component {
    name: "dock pin",
    markup: concat!(
        r#"<button class="sp-dock-pin" title="Auto-hide"><svg viewBox="0 0 16 16">"#,
        r#"<path d="M5.5 1.5h5M6.5 1.5v5L4 9.5h8L9.5 6.5v-5M8 9.5v5"/></svg></button>"#
    ),
    parts: Parts {
        handle: Some(SELF),
        ..NONE
    },
};

/// A strip along one of a [`DOCK`]'s sides holding the tabs of the stacks hidden there ([`DOCK_SIDE_TAB`]s, in
/// its body), with the [`crate::dock::Side`]'s class (`left`, `right`, `top`, `bottom`). On the left and right the
/// tabs run up and down, their text turned to read along the side. The dock has the class `side-left` (and so on)
/// for each side with a strip, keeping the room for it.
pub const DOCK_SIDE: Component = Component {
    name: "dock side",
    markup: r#"<div class="sp-dock-side"><div class="sp-dock-rail"></div></div>"#,
    parts: Parts {
        body: Some(&[0]),
        ..NONE
    },
};

/// A hidden panel's tab on a [`DOCK_SIDE`]: a click, or the pointer resting on it, slides its [`DOCK_FLYOUT`] out
/// showing the panel; it's focusable, and Enter or Space opens it too. The class `on` while its panel is out, and
/// `gap` on the first tab of each hidden stack after the first.
pub const DOCK_SIDE_TAB: Component = Component {
    name: "dock side tab",
    markup: r#"<button class="sp-dock-side-tab">_</button>"#,
    parts: Parts {
        label: Some(&[0]),
        handle: Some(SELF),
        ..NONE
    },
};

/// A hidden stack's panel slid out over a [`DOCK`] from its side: placed by the side's class (`left`...) and
/// sized across by its style. The class `open` while it's out (it slides and fades in), and `shut` once it has
/// slid back (hidden, so nothing in it takes the focus). Its [`DOCK_FLYOUT_BAR`] goes first, the panels'
/// [`DOCK_BODY`]s next (the shown one without `off`), and the [`RESIZE_EDGE`] of its inner side last.
pub const DOCK_FLYOUT: Component = Component {
    name: "dock flyout",
    markup: r#"<div class="sp-dock-flyout shut"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A [`DOCK_FLYOUT`]'s bar: the shown panel's name, and a [`DOCK_PIN`] (put last) that docks its stack back.
/// Dragged, it drags the panel out like its tab. The class `held` while it's dragged.
pub const DOCK_FLYOUT_BAR: Component = Component {
    name: "dock flyout bar",
    markup: r#"<div class="sp-dock-flyout-bar"><span class="sp-dock-flyout-title">_</span></div>"#,
    parts: Parts {
        label: Some(&[0, 0]),
        body: Some(SELF),
        handle: Some(SELF),
        ..NONE
    },
};

/// A docked panel: a title strip and a body that scrolls.
pub const PANEL: Component = Component {
    name: "panel",
    markup: r#"<section class="sp-panel"><header class="sp-panel-title">_</header><div class="sp-panel-body"></div></section>"#,
    parts: Parts {
        label: Some(&[0, 0]),
        body: Some(&[1]),
        ..NONE
    },
};

/// An app's frame, filling the view: a menu bar, a toolbar, a [`SPLIT`] and a status bar go in it, top to bottom.
pub const APP: Component = Component {
    name: "app",
    markup: r#"<div class="sp-app"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A property grid: a column of names and a column of what edits them, a [`PROP`] a row.
pub const PROPS: Component = Component {
    name: "props",
    markup: r#"<div class="sp-props"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A property grid's row: its name (its label) and what edits it (its body).
pub const PROP: Component = Component {
    name: "prop",
    markup: r#"<div class="sp-prop"><span class="sp-key">_</span><div class="sp-val"></div></div>"#,
    parts: Parts {
        label: Some(&[0, 0]),
        body: Some(&[1]),
        ..NONE
    },
};

/// A property grid's group of rows: a collapsing section, open with the class `open`.
pub const PROP_GROUP: Component = Component {
    name: "prop group",
    markup: concat!(
        r#"<div class="sp-collapse sp-pgroup"><button class="sp-head"><span class="sp-arrow"></span>"#,
        r#"<span class="sp-label">_</span></button><div class="sp-content"></div></div>"#
    ),
    parts: crate::COLLAPSE_PARTS,
};

/// A tree view: its rows ([`TREE_ITEM`]s) in one flat run, so a long tree is a list. It has `navkeys="app"`: the
/// arrow keys, Home and End come to its builder as key events, which moves the focus through its rows.
pub const TREE_VIEW: Component = Component {
    name: "tree view",
    markup: r#"<div class="sp-treeview" navkeys="app"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A tree view's row: an arrow (its handle) that opens it, an icon and a label, indented by the custom property
/// `--d` (its depth). The classes `open`, `leaf` (no children: no arrow) and `on` (selected).
pub const TREE_ITEM: Component = Component {
    name: "tree item",
    markup: concat!(
        r#"<button class="sp-titem"><span class="sp-arrow"></span><span class="sp-icon">_</span>"#,
        r#"<span class="sp-label">_</span></button>"#
    ),
    parts: Parts {
        label: Some(&[2, 0]),
        handle: Some(&[0]),
        icon: Some(&[1]),
        ..NONE
    },
};

/// A toolbar: tools and separators side by side.
pub const TOOLBAR: Component = Component {
    name: "toolbar",
    markup: r#"<div class="sp-toolbar"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A toolbar's button: an icon (shown with the class `with-icon`) and a label, on with the class `on`.
pub const TOOL: Component = Component {
    name: "tool",
    markup: r#"<button class="sp-tool"><span class="sp-icon">_</span><span class="sp-label">_</span></button>"#,
    parts: Parts {
        label: Some(&[1, 0]),
        icon: Some(&[0]),
        ..NONE
    },
};

/// A line between a toolbar's tools.
pub const TOOL_SEPARATOR: Component = Component {
    name: "tool separator",
    markup: r#"<div class="sp-toolsep"></div>"#,
    parts: NONE,
};

/// A status bar: its texts side by side, along the bottom of an [`APP`].
pub const STATUS_BAR: Component = Component {
    name: "status bar",
    markup: r#"<footer class="sp-statusbar"></footer>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A tooltip: placed with a translate (it's `position: fixed`), shown with the class `open`.
pub const TOOLTIP: Component = Component {
    name: "tooltip",
    markup: r#"<div class="sp-tooltip">_</div>"#,
    parts: Parts {
        label: Some(&[0]),
        ..NONE
    },
};

/// A log: its lines one under another, scrolled.
pub const LOG: Component = Component {
    name: "log",
    markup: r#"<div class="sp-log"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A line of a [`LOG`], colored by its level's class: `debug`, `info`, `warn` or `error`.
pub const LOG_LINE: Component = Component {
    name: "log line",
    markup: r#"<p class="sp-logline">_</p>"#,
    parts: Parts {
        label: Some(&[0]),
        ..NONE
    },
};

/// The components of this module, in the order [`crate::Kit`] keeps their templates once asked for.
pub const CONTROLS: &[Component] = &[
    TOGGLE,
    DRAG,
    SPIN,
    VEC,
    COMBO,
    OPTION,
    SEARCH,
    POPUP,
    MENU_BAR,
    MENU,
    MENU_ITEM,
    TABS,
    TAB,
    SPLIT,
    PANE,
    SPLITTER,
    PANEL,
    APP,
    PROPS,
    PROP,
    PROP_GROUP,
    TREE_VIEW,
    TREE_ITEM,
    TOOLBAR,
    TOOL,
    TOOL_SEPARATOR,
    STATUS_BAR,
    TOOLTIP,
    LOG,
    LOG_LINE,
    COLOR,
    COLOR_SQUARE,
    COLOR_STRIP,
    LIST_BOX,
    TABLE,
    TABLE_HEAD,
    TABLE_HEADING,
    TABLE_BODY,
    TABLE_ROW,
    TABLE_CELL,
    DOCK,
    DOCK_STACK,
    DOCK_TAB,
    DOCK_BODY,
    DOCK_HINT,
    DOCK_GHOST,
    DOCK_FLOAT,
    DOCK_FLOAT_BAR,
    RESIZE_EDGE,
    DOCK_CLOSE,
    DOCK_PIN,
    DOCK_SIDE,
    DOCK_SIDE_TAB,
    DOCK_FLYOUT,
    DOCK_FLYOUT_BAR,
];

/// A color: a button (its handle) showing a chip of the color (its fill) and its hex code (its value), and a popup
/// (its body) holding the picker, shown with the class `open` on the popup.
pub const COLOR: Component = Component {
    name: "color",
    markup: concat!(
        r#"<div class="sp-color"><button class="sp-swatch"><span class="sp-chip"><span class="sp-chip-fill"></span>"#,
        r#"</span><span class="sp-value">_</span></button><div class="sp-popup sp-picker"></div>"#,
        r#"<span class="sp-label">_</span></div>"#
    ),
    parts: Parts {
        label: Some(&[2, 0]),
        body: Some(&[1]),
        value: Some(&[0, 1, 0]),
        handle: Some(&[0]),
        fill: Some(&[0, 0, 0]),
        ..NONE
    },
};

/// A color picker's square of saturation (across) and value (up), pressed and dragged (its handle): its
/// background color is the hue's, and its thumb (its rail) sits at the color.
pub const COLOR_SQUARE: Component = Component {
    name: "color square",
    markup: r#"<div class="sp-sv"><span class="sp-sv-thumb"></span></div>"#,
    parts: Parts {
        handle: Some(SELF),
        rail: Some(&[0]),
        ..NONE
    },
};

/// A color picker's strip of hue, or with the class `alpha` of opacity, pressed and dragged (its handle): its
/// thumb (its rail) at the amount, over its fill (an opacity strip's gradient to the color).
pub const COLOR_STRIP: Component = Component {
    name: "color strip",
    markup: r#"<div class="sp-strip"><span class="sp-strip-fill"></span><span class="sp-strip-thumb"></span></div>"#,
    parts: Parts {
        handle: Some(SELF),
        fill: Some(&[0]),
        rail: Some(&[1]),
        ..NONE
    },
};

/// A list box: a scrolling list (its body) of [`OPTION`]s, chosen with the class `on`, and a label. Its list
/// has `navkeys="app"`: the arrow keys, Home and End come to its builder, which moves the selection.
pub const LIST_BOX: Component = Component {
    name: "list box",
    markup: r#"<div class="sp-listbox"><div class="sp-list" navkeys="app"></div><span class="sp-label">_</span></div>"#,
    parts: Parts {
        label: Some(&[1, 0]),
        body: Some(&[0]),
        ..NONE
    },
};

/// A table: its [`TABLE_HEAD`] over its [`TABLE_BODY`], which scroll sideways together. Its style sets the
/// columns' widths as custom properties (`--sp-c0` and on, and `--sp-cols` for all together), which its
/// headings and cells take.
pub const TABLE: Component = Component {
    name: "table",
    markup: r#"<div class="sp-table"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A table's row of headings ([`TABLE_HEADING`]s).
pub const TABLE_HEAD: Component = Component {
    name: "table head",
    markup: r#"<div class="sp-thead"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A column's heading: a button with its name (its label) and an arrow shown sorted with the class `asc` or
/// `desc`, and an edge (its handle) dragged to size the column.
pub const TABLE_HEADING: Component = Component {
    name: "table heading",
    markup: concat!(
        r#"<div class="sp-th"><button class="sp-th-name"><span class="sp-label">_</span><span class="sp-sort"></span>"#,
        r#"</button><span class="sp-grip"></span></div>"#
    ),
    parts: Parts {
        label: Some(&[0, 0, 0]),
        handle: Some(&[1]),
        ..NONE
    },
};

/// A table's rows ([`TABLE_ROW`]s), scrolling up and down.
pub const TABLE_BODY: Component = Component {
    name: "table body",
    markup: r#"<div class="sp-tbody"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A table's row of cells ([`TABLE_CELL`]s), selected with the class `on`.
pub const TABLE_ROW: Component = Component {
    name: "table row",
    markup: r#"<div class="sp-tr"></div>"#,
    parts: Parts {
        body: Some(SELF),
        ..NONE
    },
};

/// A table's cell: its text (its label), or what's built in it (its body).
pub const TABLE_CELL: Component = Component {
    name: "table cell",
    markup: r#"<div class="sp-td"><span class="sp-label">_</span></div>"#,
    parts: Parts {
        label: Some(&[0, 0]),
        body: Some(SELF),
        ..NONE
    },
};

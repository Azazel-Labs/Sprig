//! The kinds of widget, each with its component and the name problems call it by.

use sprig_components::{self as c, Component};

macro_rules! kinds {
    ($($kind:ident => $component:expr, $name:literal;)*) => {
        /// The kinds of widget, each with its template.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Kind {
            /// The container the context was mounted on.
            Root,
            $($kind,)*
        }

        /// How many kinds there are.
        pub(crate) const KINDS: usize = 1 + [$($name),*].len();

        /// Each kind's component: its markup and where its parts are.
        pub(crate) fn component_of(kind: Kind) -> Option<&'static Component> {
            match kind {
                Kind::Root => None,
                $(Kind::$kind => Some(&$component),)*
            }
        }

        /// What problems call each kind.
        pub(crate) fn kind_name(kind: Kind) -> &'static str {
            match kind {
                Kind::Root => "root",
                $(Kind::$kind => $name,)*
            }
        }
    };
}

kinds! {
    Text => c::TEXT, "text";
    Button => c::BUTTON, "button";
    Check => c::CHECKBOX, "checkbox";
    Radio => c::RADIO, "radio";
    Slider => c::SLIDER, "slider";
    Progress => c::PROGRESS, "progress";
    Input => c::FIELD, "input";
    Textarea => c::TEXTAREA, "textarea";
    Separator => c::SEPARATOR, "separator";
    Space => c::SPACE, "space";
    Row => c::ROW, "row";
    Grid => c::GRID, "grid";
    Group => c::GROUP, "group";
    Window => c::WINDOW, "window";
    Collapse => c::COLLAPSE, "collapsing";
    Tree => c::TREE, "tree node";
    Plot => c::PLOT, "plot";
    Html => c::HTML, "html";
    Toggle => c::TOGGLE, "toggle";
    Drag => c::DRAG, "drag";
    Spin => c::SPIN, "spin";
    Vec => c::VEC, "vector";
    Combo => c::COMBO, "combo";
    Option => c::OPTION, "option";
    Search => c::SEARCH, "search";
    Popup => c::POPUP, "popup";
    MenuBar => c::MENU_BAR, "menu bar";
    Menu => c::MENU, "menu";
    MenuItem => c::MENU_ITEM, "menu item";
    Tabs => c::TABS, "tabs";
    Tab => c::TAB, "tab";
    Split => c::SPLIT, "split";
    Pane => c::PANE, "pane";
    Splitter => c::SPLITTER, "splitter";
    Panel => c::PANEL, "panel";
    Dock => c::DOCK, "dock";
    DockStack => c::DOCK_STACK, "dock stack";
    DockTab => c::DOCK_TAB, "dock tab";
    DockBody => c::DOCK_BODY, "dock body";
    DockHint => c::DOCK_HINT, "dock hint";
    DockGhost => c::DOCK_GHOST, "dock ghost";
    DockFloat => c::DOCK_FLOAT, "dock float";
    DockFloatBar => c::DOCK_FLOAT_BAR, "dock float bar";
    ResizeEdge => c::RESIZE_EDGE, "resize edge";
    DockClose => c::DOCK_CLOSE, "dock close";
    DockPin => c::DOCK_PIN, "dock pin";
    DockSide => c::DOCK_SIDE, "dock side";
    DockSideTab => c::DOCK_SIDE_TAB, "dock side tab";
    DockFlyout => c::DOCK_FLYOUT, "dock flyout";
    DockFlyoutBar => c::DOCK_FLYOUT_BAR, "dock flyout bar";
    App => c::APP, "app";
    Props => c::PROPS, "property grid";
    Prop => c::PROP, "property";
    PropGroup => c::PROP_GROUP, "property group";
    TreeView => c::TREE_VIEW, "tree view";
    TreeItem => c::TREE_ITEM, "tree item";
    Toolbar => c::TOOLBAR, "toolbar";
    Tool => c::TOOL, "tool";
    ToolSeparator => c::TOOL_SEPARATOR, "tool separator";
    StatusBar => c::STATUS_BAR, "status bar";
    Tooltip => c::TOOLTIP, "tooltip";
    Log => c::LOG, "log";
    LogLine => c::LOG_LINE, "log line";
    Color => c::COLOR, "color";
    ColorSquare => c::COLOR_SQUARE, "color square";
    ColorStrip => c::COLOR_STRIP, "color strip";
    ListBox => c::LIST_BOX, "list box";
    Table => c::TABLE, "table";
    TableHead => c::TABLE_HEAD, "table head";
    TableHeading => c::TABLE_HEADING, "table heading";
    TableBody => c::TABLE_BODY, "table body";
    TableRow => c::TABLE_ROW, "table row";
    TableCell => c::TABLE_CELL, "table cell";
}

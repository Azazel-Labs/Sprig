//! Icons for tools and rows, as inline SVG: a tool's icon (`ui.icon(icons::MOVE)`) or a tree row's. Each is drawn
//! on a 16 by 16 grid in lines of the text's color (`.sp-icon svg` in the theme), with its solid parts (class `f`)
//! filled, so it follows the flavor and a tool's hover and disabled colors. Any `<svg>` markup of the app's own
//! works the same way.

macro_rules! icon {
    ($($markup:literal)*) => {
        concat!(r#"<svg viewBox="0 0 16 16">"#, $($markup,)* "</svg>")
    };
}

/// Arrows four ways: a move tool.
pub const MOVE: &str = icon!(r#"<path d="M8 1v14M1 8h14M6 3l2-2 2 2M6 13l2 2 2-2M3 6L1 8l2 2M13 6l2 2-2 2"/>"#);
/// A circling arrow: a rotate tool, or refresh.
pub const ROTATE: &str = icon!(r#"<path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M12.5 1.5v3h-3"/>"#);
/// A corner pulled out: a scale tool.
pub const SCALE: &str = icon!(r#"<path d="M2.5 13.5l11-11M8.5 2.5h5v5M2.5 8.5v5h5"/>"#);
/// A triangle pointing right: play.
pub const PLAY: &str = icon!(r#"<polygon class="f" points="4,2 13.5,8 4,14"/>"#);
/// Two bars: pause.
pub const PAUSE: &str = icon!(
    r#"<rect class="f" x="3" y="2" width="3.5" height="12"/><rect class="f" x="9.5" y="2" width="3.5" height="12"/>"#
);
/// A square: stop.
pub const STOP: &str = icon!(r#"<rect class="f" x="3" y="3" width="10" height="10"/>"#);
/// A cross: close or delete.
pub const CLOSE: &str = icon!(r#"<path d="M3.5 3.5l9 9M12.5 3.5l-9 9"/>"#);
/// A plus: add.
pub const PLUS: &str = icon!(r#"<path d="M8 2.5v11M2.5 8h11"/>"#);
/// A minus: remove.
pub const MINUS: &str = icon!(r#"<path d="M2.5 8h11"/>"#);
/// A magnifier: search.
pub const SEARCH: &str = icon!(r#"<circle cx="7" cy="7" r="4.5"/><path d="M10.5 10.5L14 14"/>"#);
/// Three lines: a menu.
pub const MENU: &str = icon!(r#"<path d="M2 4h12M2 8h12M2 12h12"/>"#);
/// Three dots up and down: more.
pub const MORE: &str = icon!(
    r#"<circle class="f" cx="8" cy="3" r="1.4"/><circle class="f" cx="8" cy="8" r="1.4"/>"#
    r#"<circle class="f" cx="8" cy="13" r="1.4"/>"#
);
/// A cog: settings.
pub const GEAR: &str = icon!(
    r#"<circle cx="8" cy="8" r="2.5"/><circle cx="8" cy="8" r="5"/>"#
    r#"<path d="M8 1v2M8 13v2M1 8h2M13 8h2M3 3l1.4 1.4M11.6 11.6L13 13M3 13l1.4-1.4M11.6 4.4L13 3"/>"#
);
/// A folder.
pub const FOLDER: &str = icon!(r#"<path d="M1.5 3.5h4.5l1.5 1.5h7v8h-13z"/>"#);
/// A page with a folded corner: a file.
pub const FILE: &str = icon!(r#"<path d="M3.5 1.5h6l3 3v10h-9zM9.5 1.5v3h3"/>"#);
/// An eye: visible.
pub const EYE: &str = icon!(r#"<path d="M1 8Q8 0 15 8Q8 16 1 8z"/><circle cx="8" cy="8" r="2"/>"#);
/// A camera.
pub const CAMERA: &str = icon!(r#"<path d="M1.5 4.5h3l1-2h5l1 2h3v9h-13z"/><circle cx="8" cy="8.5" r="2.5"/>"#);
/// A sun: a light.
pub const LIGHT: &str = icon!(
    r#"<circle cx="8" cy="8" r="3"/>"#
    r#"<path d="M8 1v2M8 13v2M1 8h2M13 8h2M3 3l1.4 1.4M11.6 11.6L13 13M3 13l1.4-1.4M11.6 4.4L13 3"/>"#
);
/// A box: a mesh, an object.
pub const CUBE: &str = icon!(r#"<path d="M8 1.5l6 3v7l-6 3-6-3v-7zM2 4.5l6 3 6-3M8 7.5v7"/>"#);
/// A speaker: a sound.
pub const SOUND: &str = icon!(r#"<path d="M2 6h3l4-3v10l-4-3H2zM11 5.5a3.5 3.5 0 0 1 0 5"/>"#);
/// Nested boxes: a group.
pub const GROUP: &str = icon!(r#"<rect x="1.5" y="1.5" width="9" height="9"/><path d="M5.5 14.5h9v-9"/>"#);

/// Every icon, with its name: for a gallery, or an app that picks one by name.
pub const ALL: &[(&str, &str)] = &[
    ("move", MOVE),
    ("rotate", ROTATE),
    ("scale", SCALE),
    ("play", PLAY),
    ("pause", PAUSE),
    ("stop", STOP),
    ("close", CLOSE),
    ("plus", PLUS),
    ("minus", MINUS),
    ("search", SEARCH),
    ("menu", MENU),
    ("more", MORE),
    ("gear", GEAR),
    ("folder", FOLDER),
    ("file", FILE),
    ("eye", EYE),
    ("camera", CAMERA),
    ("light", LIGHT),
    ("cube", CUBE),
    ("sound", SOUND),
    ("group", GROUP),
];

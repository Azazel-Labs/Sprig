//! The attributes Sprig knows, and what each does: for diagnostics and the guide.

/// Attributes Sprig knows, besides `data-*` and `on*`.
pub const ATTRIBUTES: &[(&str, &str)] = &[
    (
        "id",
        "Unique name, for `#id` selectors, scripts and live-reload matching",
    ),
    ("class", "Space-separated classes, for `.class` selectors"),
    ("style", "Declarations for this element alone"),
    ("src", "Resource of a lottie, img or scene"),
    ("loop", "Repeats a lottie's animation instead of holding its last frame"),
    ("alt", "Text alternative of an img"),
    (
        "href",
        "Target of a link or a stylesheet link; the svg element a use draws, or the gradient one starts from",
    ),
    (
        "start",
        "First ordinal of an ordered list; author CSS can override the counter reset",
    ),
    (
        "reversed",
        "An ordered list counts downward; without start it counts its list items",
    ),
    ("rel", "Relation of a link element (`stylesheet`)"),
    (
        "media",
        "Media query list controlling a style element or stylesheet link",
    ),
    (
        "value",
        "Value of an input or option; setting it replaces what was typed, or moves a range input. A checkbox's or radio button's is only text, `on` when it's left out; an option's is its text when it's left out",
    ),
    (
        "selected",
        "Chooses an option of a select; when several have it, the last does, unless the select is `multiple`",
    ),
    (
        "multiple",
        "Makes a select a list box that can choose any number of options: Ctrl or Shift with a click or an arrow key",
    ),
    (
        "size",
        "How many rows of options a select shows; over 1, it's a list box (4 rows when `multiple` leaves it out)",
    ),
    (
        "label",
        "What an option shows in place of its text; an optgroup's heading",
    ),
    (
        "checked",
        "Checks a checkbox or radio button; it then matches `:checked`, and in a radio group the others uncheck",
    ),
    ("min", "Lowest value of a range input (0 when left out)"),
    (
        "max",
        "Highest value of a range input (100 when left out, and never below `min`)",
    ),
    (
        "step",
        "What a range input's value moves by, from `min` (1 when left out); `any` takes every value",
    ),
    (
        "for",
        "The `id` of the checkbox or radio button a label activates; without it, the first one it holds",
    ),
    (
        "placeholder",
        "Hint text of an empty input; it then matches `:placeholder-shown`",
    ),
    ("maxlength", "Most characters an input takes"),
    (
        "inputmode",
        "The keyboard a text field wants: none, text, decimal, numeric, tel, search, email or url",
    ),
    (
        "enterkeyhint",
        "What a text field's Enter key says and does: enter, done, go, next, previous, search or send",
    ),
    (
        "autocapitalize",
        "When Shift turns on by itself: none, sentences, words or characters (a field's or form's)",
    ),
    (
        "autocorrect",
        "`on` or `off`: whether the keyboard corrects and suggests words (a field's or form's)",
    ),
    (
        "spellcheck",
        "`true` or `false`: whether a text field's words are checked; `autocorrect` when it's left out",
    ),
    (
        "disabled",
        "Disables a control; matches `:disabled`, and can't be focused",
    ),
    (
        "tabindex",
        "Makes an element focusable; 0 or more puts it in the Tab order too, positive values first in their order",
    ),
    ("hidden", "Removes the element from rendering, like `display: none`"),
    (
        "draggable",
        "`true` lets the pointer drag the element onto a `dropzone`; it follows the pointer and matches `:dragging`",
    ),
    (
        "drag-type",
        "What a `draggable` element carries, for a `dropzone`'s list to name: `element` when it's left out",
    ),
    (
        "drag-value",
        "What a `draggable` element carries for the app to read on the drop: its `id` when it's left out",
    ),
    (
        "drag-image",
        "`none` keeps a `draggable` element in place while it's dragged",
    ),
    (
        "dropzone",
        "Makes the element a drop target for what its list names: `files`, `text`, `url`, a MIME type, `.ext`, or a          `drag-type`; empty takes anything. Matches `:drop`, and `:drop(active)` under the drag",
    ),
    (
        "drop-action",
        "`move` moves a page element dropped on this `dropzone` into it, placed where it was let go among the draggable children",
    ),
    (
        "navkeys",
        "`app` keeps arrows, Home/End and PageUp/PageDown inside the element for the app: they don't move focus or scroll, and come as key events; native fields and controls handle their own keys first; `dpad` leaves a slider, closed select, radio button or one-line field Left and Right, turns a checkbox off and on with Left and Right, moves the focus on Up and Down, and toggles checks on Enter",
    ),
    ("title", "Tooltip text"),
    (
        "type",
        "Kind of an input (`text`, `search`, `email`, `url`, `tel`, `number`, and `password`, shown as dots; `checkbox`, `radio` and `range`) or button",
    ),
    (
        "name",
        "Name of a control or meta element; radio buttons with one name in one form are a group",
    ),
    ("lang", "Language of the content"),
    (
        "cite",
        "Source URL metadata for a quotation; does not fetch or navigate",
    ),
    (
        "dir",
        "Base direction: `ltr` or `rtl`; automatic direction and inline isolation remain incomplete",
    ),
    ("charset", "Encoding of a meta element (always UTF-8)"),
    ("content", "Value of a meta element"),
    ("xmlns", "XML namespace of an svg; ignored"),
    ("version", "SVG version; ignored"),
    (
        "viewbox",
        "`viewBox`: the svg coordinates its content box shows (min-x min-y width height)",
    ),
    (
        "preserveaspectratio",
        "`preserveAspectRatio`: how a viewBox of another shape fits (`none`, or an alignment like `xMidYMid` and `meet` or `slice`)",
    ),
    (
        "width",
        "Width of an svg or lottie (when CSS leaves it auto), an svg rect, a nested svg, a use's symbol viewport, or a mask's region",
    ),
    (
        "height",
        "Height of an svg or lottie (when CSS leaves it auto), an svg rect, a nested svg, a use's symbol viewport, or a mask's region",
    ),
    (
        "fill",
        "Paint inside an svg shape: a color, `currentColor` or `none`; inherited",
    ),
    ("fill-rule", "`nonzero` or `evenodd`; inherited"),
    (
        "clip-rule",
        "How a clip path's shape decides what's inside: `nonzero` or `evenodd`; inherited",
    ),
    (
        "clip-path",
        "Clips an svg element: `url(#id)` of a `clipPath`, or a basic shape",
    ),
    ("mask", "Masks an svg element: `url(#id)` of a `mask`"),
    (
        "mask-type",
        "Whether a `mask` masks by `luminance` (the default) or `alpha`",
    ),
    (
        "maskunits",
        "`objectBoundingBox` (the default: fractions of the masked element's bounds) or `userSpaceOnUse`: a mask's region",
    ),
    (
        "maskcontentunits",
        "`userSpaceOnUse` (the default) or `objectBoundingBox`: the coordinates of what a mask draws",
    ),
    (
        "clippathunits",
        "`userSpaceOnUse` (the default) or `objectBoundingBox`: a clip path's coordinates",
    ),
    ("fill-opacity", "Opacity of the fill; inherited"),
    (
        "stroke",
        "Paint of an svg shape's outline: a color, `currentColor` or `none`; inherited",
    ),
    ("stroke-width", "Width of the outline, in user units; inherited"),
    ("stroke-linecap", "`butt`, `round` or `square`; inherited"),
    ("stroke-linejoin", "`miter`, `round` or `bevel`; inherited"),
    (
        "stroke-miterlimit",
        "Longest miter, over the stroke width, before it's beveled; inherited",
    ),
    ("stroke-opacity", "Opacity of the outline; inherited"),
    ("opacity", "Opacity of an svg shape or group"),
    (
        "transform",
        "Transform of an svg shape or group (`translate`, `scale`, `rotate`, `skewX`, `skewY`, `matrix`)",
    ),
    ("d", "Path data of an svg path"),
    ("dx", "How far svg text or a tspan moves right from where it would be"),
    ("dy", "How far svg text or a tspan moves down from where it would be"),
    (
        "text-anchor",
        "Where svg text sits on its `x`: `start`, `middle` or `end`; inherited",
    ),
    (
        "dominant-baseline",
        "Which line of svg text sits on its `y`: `auto`, `middle`, `central`, `hanging`, `text-top` or `text-bottom`; inherited",
    ),
    ("font-family", "Font of svg text; inherited"),
    ("font-size", "Size of svg text, in user units; inherited"),
    ("font-weight", "Weight of svg text; inherited"),
    ("font-style", "`normal` or `italic` svg text; inherited"),
    (
        "x",
        "Left of an svg rect, a nested svg or a mask's region, or how far a use moves right",
    ),
    (
        "y",
        "Top of an svg rect, a nested svg or a mask's region, or how far a use moves down",
    ),
    ("rx", "Horizontal radius of an svg ellipse or rect corner"),
    ("ry", "Vertical radius of an svg ellipse or rect corner"),
    ("cx", "Center x of an svg circle or ellipse"),
    ("cy", "Center y of an svg circle or ellipse"),
    ("r", "Radius of an svg circle"),
    ("x1", "Start x of an svg line"),
    ("y1", "Start y of an svg line"),
    ("x2", "End x of an svg line"),
    ("y2", "End y of an svg line"),
    ("points", "Points of an svg polyline or polygon (x,y pairs)"),
    (
        "stroke-dasharray",
        "Dash and gap lengths of an svg outline, or `none`; inherited",
    ),
    (
        "stroke-dashoffset",
        "How far into the dash pattern an outline starts; inherited",
    ),
    ("fx", "Focal point x of an svg radial gradient"),
    ("fy", "Focal point y of an svg radial gradient"),
    ("offset", "Where a gradient stop falls, 0 to 1 or a percentage"),
    ("stop-color", "Color of a gradient stop"),
    ("stop-opacity", "Opacity of a gradient stop"),
    (
        "gradientunits",
        "`objectBoundingBox` (the default: fractions of the shape's bounds) or `userSpaceOnUse`",
    ),
    ("gradienttransform", "Transform of an svg gradient"),
    (
        "spreadmethod",
        "`pad`, `reflect` or `repeat`: how a gradient goes on past its ends",
    ),
    (
        "xlink:href",
        "An svg gradient whose stops and attributes this one starts from",
    ),
];

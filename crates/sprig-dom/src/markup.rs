//! The markup parser: HTML-shaped, but strict.
//!
//! Tags and attribute names are lowercase, every element that isn't void is closed, attribute values are quoted.
//! Where HTML would repair a mistake into a different tree, Sprig reports it at the place it happened and keeps
//! going with the most likely reading, so one typo yields one diagnostic.

use std::borrow::Cow;

use crate::atom::{Atom, Atoms};
use crate::diag::{Diagnostic, SourceId, Span, suggest};
use crate::tree::{Attr, Element, NodeId, NodeKind, Tree};
use sprig_hash::SmallString;

/// Whether Sprig does what a name means yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Supported,
    /// Accepted and kept in the tree, but without its behavior until the named milestone.
    Planned(&'static str),
}

pub struct ElementSpec {
    pub name: &'static str,
    pub meaning: &'static str,
    pub status: Status,
}

const fn el(name: &'static str, meaning: &'static str) -> ElementSpec {
    ElementSpec {
        name,
        meaning,
        status: Status::Supported,
    }
}

const fn planned(name: &'static str, meaning: &'static str, milestone: &'static str) -> ElementSpec {
    ElementSpec {
        name,
        meaning,
        status: Status::Planned(milestone),
    }
}

/// Every element Sprig knows.
pub const ELEMENTS: &[ElementSpec] = &[
    el("html", "Document element"),
    el("head", "Metadata; not rendered"),
    el("body", "The page's content"),
    el("title", "Document title; not rendered"),
    el("meta", "Metadata; ignored"),
    el("link", "`rel=\"stylesheet\" href=\"...\"` loads a style sheet"),
    el("style", "An embedded style sheet"),
    el("div", "Block container"),
    el("section", "Block container"),
    el("header", "Block container"),
    el("footer", "Block container"),
    el("nav", "Block container"),
    el("main", "Block container"),
    el("aside", "Block container"),
    el("article", "Block container"),
    el("form", "Block container"),
    el("address", "Block container, italic"),
    el("blockquote", "Block container, indented 40px each side"),
    el("figure", "Block container, indented 40px each side"),
    el("figcaption", "Block container"),
    el("dl", "Block container: a list of terms (`dt`) and descriptions (`dd`)"),
    el("dt", "Block container: a term"),
    el("dd", "Block container: a description, indented 40px"),
    el("ul", "Block container (no list markers yet)"),
    el("ol", "Block container (no list markers yet)"),
    el("li", "Block container"),
    el("p", "Paragraph"),
    el("h1", "Heading"),
    el("h2", "Heading"),
    el("h3", "Heading"),
    el("h4", "Heading"),
    el("h5", "Heading"),
    el("h6", "Heading"),
    el("span", "Inline text run"),
    el(
        "a",
        "Inline text run; with an `href` it's focusable and Enter activates it (links navigate through scripts, M2)",
    ),
    el("b", "Inline text run, bold"),
    el("strong", "Inline text run, bold"),
    el("i", "Inline text run, italic"),
    el("em", "Inline text run, italic"),
    el("small", "Inline text run, smaller"),
    el("sub", "Inline text run, smaller and lowered (subscript)"),
    el("sup", "Inline text run, smaller and raised (superscript)"),
    el("code", "Inline text run, monospace"),
    el("kbd", "Inline text run, monospace: keys to press"),
    el("samp", "Inline text run, monospace: a program's output"),
    el("var", "Inline text run, italic"),
    el("cite", "Inline text run, italic"),
    el("dfn", "Inline text run, italic"),
    el("mark", "Inline text run, highlighted"),
    el("s", "Inline text run, struck through"),
    el("del", "Inline text run, struck through"),
    el("u", "Inline text run, underlined"),
    el("ins", "Inline text run, underlined"),
    el("abbr", "Inline text run; with a `title`, underlined with dots"),
    el("time", "Inline text run"),
    el("label", "Inline text run"),
    el("br", "Line break"),
    el("hr", "Horizontal rule"),
    el(
        "button",
        "A clickable container that shrinks to its content; focusable, and Enter or Space activates it",
    ),
    el(
        "canvas",
        "A box the host draws into between Sprig's own drawing (a game view, a 3D model, video); its children are fallback content and aren't rendered",
    ),
    el(
        "svg",
        "Vector drawing, sized like an image (`width`, `height`, `viewBox`); its shapes draw in its content box",
    ),
    el(
        "g",
        "Groups shapes in an svg, passing them its presentation attributes and `transform`",
    ),
    el("path", "An svg shape drawn from path data (`d`)"),
    el("rect", "An svg rectangle (`x`, `y`, `width`, `height`, `rx`, `ry`)"),
    el("circle", "An svg circle (`cx`, `cy`, `r`)"),
    el("ellipse", "An svg ellipse (`cx`, `cy`, `rx`, `ry`)"),
    el("line", "An svg line (`x1`, `y1`, `x2`, `y2`)"),
    el("polyline", "An svg polyline (`points`)"),
    el("polygon", "An svg polygon (`points`)"),
    el(
        "defs",
        "Holds svg definitions (gradients, clip paths, masks, symbols) that aren't drawn themselves",
    ),
    el(
        "clippath",
        "An svg clip path: what its shapes cover, for `clip-path=\"url(#id)\"` (`clipPathUnits`, `transform`)",
    ),
    el(
        "mask",
        "An svg mask: what it draws shows what names it with `mask=\"url(#id)\"`, by luminance or alpha (`mask-type`), in a region (`maskUnits`, `x`, `y`, `width`, `height`, `maskContentUnits`)",
    ),
    el(
        "text",
        "Svg text at `x`, `y` (moved by `dx`, `dy`), in its font properties, set by `text-anchor` and `dominant-baseline`, painted like a shape",
    ),
    el(
        "tspan",
        "A run of svg text in its own paint and font; `x`, `y`, `dx` or `dy` start it somewhere else",
    ),
    el(
        "symbol",
        "An svg drawing drawn only where a `use` names it, in a viewport of the use's size (`viewBox`)",
    ),
    el(
        "use",
        "Draws the svg element its `href` names, moved by `x` and `y`, inheriting the use's paint",
    ),
    el(
        "lineargradient",
        "An svg gradient along a line (`x1`, `y1`, `x2`, `y2`), painted with `fill=\"url(#id)\"`",
    ),
    el(
        "radialgradient",
        "An svg gradient out from a center (`cx`, `cy`, `r`, `fx`, `fy`), painted with `fill=\"url(#id)\"`",
    ),
    el(
        "stop",
        "A color of an svg gradient (`offset`, `stop-color`, `stop-opacity`)",
    ),
    el(
        "lottie",
        "A Lottie (Bodymovin) animation from a JSON file (`src`), sized like an svg (`width`, `height`) and fitted into its content box; `loop` repeats it; its children are fallback content",
    ),
    el(
        "img",
        "An image from a file (`src`): PNG, QOI, BMP, TGA, or DDS or KTX2 with or without BC1–BC7 blocks; sized by its `width` and `height`, then by the image; placed in its content box by `object-fit` and `object-position`. It's a block, not inline",
    ),
    el(
        "input",
        "Single-line text entry, edited by each user apart with their own caret and selection, from a physical keyboard or a built-in on-screen one (`value`, `placeholder`, `maxlength`, `type=\"password\"`); or a checkbox, radio button or slider (`type=\"checkbox\"`, `\"radio\"`, `\"range\"`, with `checked`, `name`, `min`, `max`, `step`)",
    ),
    el(
        "select",
        "A drop-down list of its `option`s, showing the chosen one; a click, Space or Enter opens it (`:open`), the arrow keys choose (`disabled` turns it off)",
    ),
    el(
        "option",
        "A choice in a `select`, which shows its `label` or text and reports its `value` (or text); `selected` chooses it, and the chosen one matches `:checked`",
    ),
    el(
        "optgroup",
        "A group of a `select`'s options under a heading (`label`); `disabled` turns them all off",
    ),
    el(
        "textarea",
        "Text entry over several lines, wrapped and scrolled: its text is the starting value (tags in it are text too), and it shows `placeholder` while empty",
    ),
    planned("scene", "A Speedline .pvs scene (`src`)", "M5"),
    planned(
        "script",
        "Behavior; Sprig's script protocol replaces inline scripts",
        "M2",
    ),
];

/// Elements without content or an end tag.
const VOID: &[&str] = &["br", "hr", "img", "input", "link", "meta"];

/// Elements whose end tag HTML lets a page leave out: the next of their kind, or their parent's end, closes them.
/// Sprig reads them as HTML does and warns.
const OPTIONAL_END: &[&str] = &["li", "option", "optgroup", "dt", "dd", "tr", "td", "th", "p"];

/// Start tags that close an open `<p>` in HTML: block-level elements, which a paragraph can't hold.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "div",
    "dl",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "menu",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// Whether a `<start>` tag closes `open` when that's the innermost open element, as HTML has it: `<li>a<li>b`
/// is two items, not one inside the other.
fn start_closes(open: &str, start: &str) -> bool {
    match open {
        "li" => start == "li",
        "option" => matches!(start, "option" | "optgroup"),
        "optgroup" => start == "optgroup",
        "dt" | "dd" => matches!(start, "dt" | "dd"),
        "tr" => start == "tr",
        "td" | "th" => matches!(start, "td" | "th" | "tr"),
        "p" => CLOSES_P.contains(&start),
        _ => false,
    }
}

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
    ("rel", "Relation of a link element (`stylesheet`)"),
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
        "navkeys",
        "`app` keeps the arrow keys, Home and End inside the element for the app: they don't move the focus or scroll, and come as key events (a tree or a menu moves the focus itself)",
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

/// SVG's mixed-case names, accepted as written and kept lowercase.
const SVG_CASE: &[&str] = &[
    "viewBox",
    "preserveAspectRatio",
    "linearGradient",
    "radialGradient",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "clipPath",
    "clipPathUnits",
    "maskUnits",
    "maskContentUnits",
];

/// A `<style>` element's text, parsed as a style sheet by the caller.
#[derive(Clone, Debug)]
pub struct StyleBlock {
    pub text: String,
    /// Byte offset of the text in the page, so the sheet's diagnostics point into the page.
    pub offset: u32,
}

/// A `<link rel="stylesheet" href="...">`.
#[derive(Clone, Debug)]
pub struct StyleLink {
    pub href: String,
    pub span: Span,
    /// How many `<style>` blocks come before it in the page: its sheet goes after theirs and before the rest, so
    /// the cascade sees sheets in the page's order.
    pub after_blocks: usize,
}

/// What [`parse`] makes of a page.
#[derive(Clone, Debug)]
pub struct Markup {
    pub tree: Tree,
    pub style_blocks: Vec<StyleBlock>,
    pub style_links: Vec<StyleLink>,
    pub diagnostics: Vec<Diagnostic>,
    /// What the parser made of each tag name it read, by atom: a name it never read as a tag was never asked of.
    tags: Vec<Known>,
}

impl Markup {
    /// Whether the page has a start tag named `tag` (though error recovery may have left that element out of the
    /// tree): a page without one needs no search for it.
    pub fn read_tag(&self, tag: Atom) -> bool {
        self.tags.get(tag.index()).is_some_and(|k| *k != Known::NotAsked)
    }
}

pub fn element_spec(name: &str) -> Option<&'static ElementSpec> {
    ELEMENTS.iter().find(|e| e.name == name)
}

/// Parses a page into a tree under a [`NodeKind::Document`] root.
pub fn parse(source: SourceId, text: &str, atoms: &mut Atoms) -> Markup {
    let mut p = Parser {
        src: source,
        text,
        bytes: text.as_bytes(),
        pos: 0,
        atoms,
        // A page has about a node per `<`: an element's start and end tags count it and the text beside it.
        tree: Tree::with_capacity(text.bytes().filter(|&b| b == b'<').count() + 1),
        stack: Vec::new(),
        out_styles: Vec::new(),
        out_links: Vec::new(),
        diags: Vec::new(),
        specs: Vec::new(),
        attributes: Vec::new(),
    };
    p.run();
    // The guess counts end tags too: what it made room for past the page's nodes is given back.
    p.tree.shrink_to_fit();
    Markup {
        tree: p.tree,
        style_blocks: p.out_styles,
        style_links: p.out_links,
        diagnostics: p.diags,
        tags: p.specs,
    }
}

struct Open<'a> {
    node: NodeId,
    name: Cow<'a, str>,
    span: Span,
}

struct Parser<'a> {
    src: SourceId,
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
    atoms: &'a mut Atoms,
    tree: Tree,
    stack: Vec<Open<'a>>,
    out_styles: Vec<StyleBlock>,
    out_links: Vec<StyleLink>,
    diags: Vec<Diagnostic>,
    /// What [`element_spec`] said of each tag name, by atom, once asked (see [`Parser::spec`]).
    specs: Vec<Known>,
    /// Whether each attribute name is one Sprig knows, by atom, once asked (see [`Parser::known_attribute`]).
    attributes: Vec<Known>,
}

/// What a parser found out about a name, kept by its atom so each distinct name is looked up once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Known {
    NotAsked,
    No,
    /// Yes: for a tag, its place in [`ELEMENTS`].
    Yes(u16),
}

impl<'a> Parser<'a> {
    /// [`element_spec`] of the tag name `name`, interned as `tag`.
    fn spec(&mut self, tag: Atom, name: &str) -> Option<&'static ElementSpec> {
        if self.specs.len() <= tag.index() {
            self.specs.resize(self.atoms.len(), Known::NotAsked);
        }
        let known = match self.specs[tag.index()] {
            Known::NotAsked => {
                let k = ELEMENTS
                    .iter()
                    .position(|e| e.name == name)
                    .map_or(Known::No, |i| Known::Yes(i as u16));
                self.specs[tag.index()] = k;
                k
            }
            k => k,
        };
        match known {
            Known::Yes(i) => Some(&ELEMENTS[usize::from(i)]),
            _ => None,
        }
    }

    /// Whether the attribute name `name`, interned as `atom`, is one Sprig knows (or a `data-` or `on` one).
    fn known_attribute(&mut self, atom: Atom, name: &str) -> bool {
        if self.attributes.len() <= atom.index() {
            self.attributes.resize(self.atoms.len(), Known::NotAsked);
        }
        if self.attributes[atom.index()] == Known::NotAsked {
            let known =
                ATTRIBUTES.iter().any(|(n, _)| *n == name) || name.starts_with("data-") || name.starts_with("on");
            self.attributes[atom.index()] = if known { Known::Yes(0) } else { Known::No };
        }
        self.attributes[atom.index()] != Known::No
    }

    fn parent(&self) -> NodeId {
        self.stack.last().map_or(self.tree.root(), |o| o.node)
    }

    fn error(&mut self, code: &'static str, span: Span, msg: impl Into<String>) -> &mut Diagnostic {
        self.diags.push(Diagnostic::error(code, self.src, span, msg));
        self.diags.last_mut().unwrap()
    }

    fn warn(&mut self, code: &'static str, span: Span, msg: impl Into<String>) -> &mut Diagnostic {
        self.diags.push(Diagnostic::warning(code, self.src, span, msg));
        self.diags.last_mut().unwrap()
    }

    fn starts_with(&self, s: &str) -> bool {
        self.bytes[self.pos..].starts_with(s.as_bytes())
    }

    fn run(&mut self) {
        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == b'<' {
                if self.starts_with("<!--") {
                    self.comment();
                } else if self.starts_with("</") {
                    self.end_tag();
                } else if self.starts_with("<!") {
                    // <!doctype html> and the like.
                    match self.text[self.pos..].find('>') {
                        Some(i) => self.pos += i + 1,
                        None => self.pos = self.bytes.len(),
                    }
                } else if self.bytes.get(self.pos + 1).is_some_and(|b| b.is_ascii_alphabetic()) {
                    self.start_tag();
                } else {
                    let span = Span::new(self.pos, self.pos + 1);
                    self.error("stray-less-than", span, "`<` that doesn't start a tag").help =
                        Some("write `&lt;` for a literal `<`".into());
                    self.text_run(self.pos + 1);
                }
            } else {
                let end = self.text[self.pos..]
                    .find('<')
                    .map_or(self.bytes.len(), |i| self.pos + i);
                self.text_run(end);
            }
        }
        while let Some(open) = self.stack.pop() {
            let name = open.name.clone();
            let help = Some(format!("add `</{name}>` where its content ends"));
            if OPTIONAL_END.contains(&&*name) {
                self.warn(
                    "implied-end-tag",
                    open.span,
                    format!("`<{name}>` is closed by the end of the page"),
                )
                .help = help;
            } else {
                self.error("unclosed-element", open.span, format!("`<{name}>` is never closed"))
                    .help = help;
            }
        }
    }

    fn comment(&mut self) {
        let start = self.pos;
        match self.text[self.pos + 4..].find("-->") {
            Some(i) => self.pos += 4 + i + 3,
            None => {
                self.pos = self.bytes.len();
                self.error(
                    "unclosed-comment",
                    Span::new(start, start + 4),
                    "comment is never closed",
                )
                .help = Some("end it with `-->`".into());
            }
        }
    }

    /// Text from `pos` to `end`, with character references decoded.
    fn text_run(&mut self, end: usize) {
        let start = self.pos;
        let raw = &self.text[start..end];
        self.pos = end;
        let decoded = self.decode(raw, start);
        let parent = self.parent();
        // Merge with a preceding text node (a stray `<` splits runs).
        if let Some(last) = self.tree.node(parent).last_child()
            && let NodeKind::Text(t) = &mut self.tree.get_mut(last).unwrap().kind
        {
            t.push_str(&decoded);
            return;
        }
        let node = self.tree.create(NodeKind::Text(decoded), Span::new(start, end));
        self.tree.append(parent, node);
    }

    fn decode(&mut self, raw: &str, base: usize) -> SmallString {
        if !raw.contains('&') {
            return raw.into();
        }
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        let mut off = base;
        while let Some(i) = rest.find('&') {
            out.push_str(&rest[..i]);
            off += i;
            rest = &rest[i..];
            let end = rest[1..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
                .map(|e| e + 1)
                .unwrap_or(rest.len());
            let name = &rest[1..end];
            let has_semi = rest[end..].starts_with(';');
            match has_semi && decode_entity(name, &mut out) {
                true => {
                    rest = &rest[end + 1..];
                    off += end + 1;
                }
                false => {
                    if !name.is_empty() {
                        let span = Span::new(off, off + end + usize::from(has_semi));
                        let msg = if has_semi {
                            format!("unknown character reference `&{name};`")
                        } else {
                            format!("character reference `&{name}` without a `;`")
                        };
                        self.warn("bad-character-reference", span, msg).help =
                            Some("write `&amp;` for a literal `&`".into());
                    }
                    out.push('&');
                    rest = &rest[1..];
                    off += 1;
                }
            }
        }
        out.push_str(rest);
        out.into()
    }

    fn name_at(&self, mut i: usize) -> usize {
        while i < self.bytes.len()
            && matches!(self.bytes[i], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b':' | b'.' | b'@')
        {
            i += 1;
        }
        i
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn lowercase_name(&mut self, start: usize, end: usize, what: &str) -> Cow<'a, str> {
        let text = self.text;
        let raw = &text[start..end];
        // Every SVG name has a capital.
        if !raw.bytes().any(|b| b.is_ascii_uppercase()) {
            return Cow::Borrowed(raw);
        }
        if SVG_CASE.contains(&raw) {
            return Cow::Owned(raw.to_ascii_lowercase());
        }
        {
            let lower = raw.to_ascii_lowercase();
            self.warn(
                "uppercase-name",
                Span::new(start, end),
                format!("{what} `{raw}` isn't lowercase"),
            )
            .help = Some(format!("write `{lower}`"));
            Cow::Owned(lower)
        }
    }

    fn start_tag(&mut self) {
        let tag_start = self.pos;
        let name_end = self.name_at(self.pos + 1);
        let name = self.lowercase_name(self.pos + 1, name_end, "tag name");
        let name_span = Span::new(self.pos + 1, name_end);
        self.pos = name_end;

        let tag = self.atoms.intern(&name);
        match self.spec(tag, &name) {
            None => {
                let help = suggest(&name, ELEMENTS.iter().map(|e| e.name)).map_or_else(
                    || "it renders as an inline text run; `sprig spec` lists the elements Sprig knows".to_string(),
                    |s| format!("did you mean `<{s}>`?"),
                );
                self.warn(
                    "unknown-element",
                    name_span,
                    format!("`<{name}>` isn't an element Sprig knows"),
                )
                .help = Some(help);
            }
            Some(ElementSpec {
                status: Status::Planned(m),
                ..
            }) => {
                let m = *m;
                self.warn("planned-element", name_span, format!("`<{name}>` is planned for {m}"))
                    .help = Some("it's kept in the tree but renders nothing yet".into());
            }
            Some(_) => {}
        }

        let mut element = Element::new(tag);
        let mut self_closing = false;
        loop {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                self.error(
                    "unclosed-tag",
                    Span::new(tag_start, name_end),
                    format!("`<{name}` has no `>`"),
                );
                return;
            }
            match self.bytes[self.pos] {
                b'>' => {
                    self.pos += 1;
                    break;
                }
                b'/' if self.bytes.get(self.pos + 1) == Some(&b'>') => {
                    self.pos += 2;
                    self_closing = true;
                    break;
                }
                _ => {}
            }
            if !self.attribute(&name, &mut element) {
                // Not an attribute: skip a character so we always make progress.
                let span = Span::new(self.pos, self.pos + 1);
                let c = self.text[self.pos..].chars().next().unwrap();
                self.error("bad-attribute", span, format!("unexpected `{c}` in a tag"));
                self.pos += c.len_utf8();
            }
        }

        let span = Span::new(tag_start, self.pos);
        // As in HTML: a second `<head>` is left out, and `</head>` is optional, so `<body>` closes the head.
        if name == "head" && self.stack.iter().any(|o| o.name == "head") {
            self.warn("duplicate-head", span, "a page has one `<head>`; this one is left out")
                .help = Some(if self_closing {
                "`<head/>` opens a head; write `</head>` to close one".into()
            } else {
                "remove it".into()
            });
            return;
        }
        if name == "body" && self.stack.last().is_some_and(|o| o.name == "head") {
            self.stack.pop();
        }
        while let Some(open) = self.stack.last()
            && start_closes(&open.name, &name)
        {
            let open = self.stack.pop().expect("an open element");
            let msg = format!("`<{}>` is closed by the `<{name}>` after it", open.name);
            self.warn("implied-end-tag", open.span, msg).help = Some(format!("add `</{}>` before it", open.name));
        }
        if name == "link" {
            self.link(&element, span);
        }
        let node = self.tree.create(NodeKind::Element(element), span);
        let parent = self.parent();
        self.tree.append(parent, node);

        if VOID.contains(&&*name) || self_closing {
            return;
        }
        if name == "style" || name == "script" || name == "textarea" {
            self.raw_text(&name, node, span);
            return;
        }
        self.stack.push(Open { node, name, span });
    }

    fn link(&mut self, element: &Element, span: Span) {
        let rel = self.atoms.intern("rel");
        let href = self.atoms.intern("href");
        if element
            .attr(rel)
            .is_some_and(|a| a.value.split_ascii_whitespace().any(|v| v == "stylesheet"))
            && let Some(h) = element.attr(href)
        {
            self.out_links.push(StyleLink {
                href: h.value.to_string(),
                span,
                after_blocks: self.out_styles.len(),
            });
        }
    }

    /// The content of `<style>`, `<script>` or `<textarea>` (`node`): text up to the end tag, unparsed. A
    /// textarea's is its text node, with character references decoded and a line break right after the start tag
    /// left out, as in HTML.
    fn raw_text(&mut self, name: &str, node: NodeId, span: Span) {
        let close = format!("</{name}");
        if name == "textarea" {
            let rest = &self.text[self.pos..];
            self.pos += if rest.starts_with("\r\n") {
                2
            } else {
                usize::from(rest.starts_with('\n'))
            };
        }
        let start = self.pos;
        let end = self.text[start..].find(&close).map_or(self.bytes.len(), |i| start + i);
        if name == "style" {
            self.out_styles.push(StyleBlock {
                text: self.text[start..end].to_string(),
                offset: start as u32,
            });
        } else if name == "textarea" && end > start {
            let text = self.text;
            let decoded = self.decode(&text[start..end], start);
            let t = self.tree.create(NodeKind::Text(decoded), Span::new(start, end));
            self.tree.append(node, t);
        }
        self.pos = end;
        if end == self.bytes.len() {
            self.error("unclosed-element", span, format!("`<{name}>` is never closed"))
                .help = Some(format!("add `</{name}>`"));
            return;
        }
        match self.text[self.pos..].find('>') {
            Some(i) => self.pos += i + 1,
            None => self.pos = self.bytes.len(),
        }
    }

    /// One attribute at `pos`; false if there isn't one.
    fn attribute(&mut self, tag: &str, element: &mut Element) -> bool {
        let start = self.pos;
        let end = self.name_at(start);
        if end == start {
            return false;
        }
        let name = self.lowercase_name(start, end, "attribute name");
        let name_span = Span::new(start, end);
        self.pos = end;
        self.skip_ws();
        let (value, value_span) = if self.bytes.get(self.pos) == Some(&b'=') {
            self.pos += 1;
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&q @ (b'"' | b'\'')) => {
                    let vstart = self.pos + 1;
                    match self.text[vstart..].find(q as char) {
                        Some(i) => {
                            self.pos = vstart + i + 1;
                            let raw = &self.text[vstart..vstart + i];
                            (self.decode(raw, vstart), Span::new(vstart, vstart + i))
                        }
                        None => {
                            self.error(
                                "unclosed-attribute",
                                Span::new(self.pos, self.pos + 1),
                                "attribute value is never closed",
                            );
                            self.pos = self.bytes.len();
                            return true;
                        }
                    }
                }
                _ => {
                    let vstart = self.pos;
                    while self.pos < self.bytes.len()
                        && !self.bytes[self.pos].is_ascii_whitespace()
                        && self.bytes[self.pos] != b'>'
                    {
                        self.pos += 1;
                    }
                    let raw = SmallString::from(&self.text[vstart..self.pos]);
                    self.warn(
                        "unquoted-attribute",
                        Span::new(vstart, self.pos),
                        "attribute value isn't quoted",
                    )
                    .help = Some(format!("write {name}=\"{raw}\""));
                    (raw, Span::new(vstart, self.pos))
                }
            }
        } else {
            (SmallString::new(), Span::new(end, end))
        };

        let atom = self.atoms.intern(&name);
        if !self.known_attribute(atom, &name) {
            let help = suggest(&name, ATTRIBUTES.iter().map(|(n, _)| *n)).map_or_else(
                || "use a `data-` attribute for your own data".to_string(),
                |s| format!("did you mean `{s}`?"),
            );
            self.warn(
                "unknown-attribute",
                name_span,
                format!("`{name}` isn't an attribute Sprig knows on `<{tag}>`"),
            )
            .help = Some(help);
        }
        if element.attr(atom).is_some() {
            self.warn("duplicate-attribute", name_span, format!("`{name}` is given twice"))
                .help = Some("the first one counts".into());
            return true;
        }
        match &*name {
            "id" => element.id = Some(self.atoms.intern(value.trim())),
            "class" => element.classes = value.split_ascii_whitespace().map(|c| self.atoms.intern(c)).collect(),
            _ => {}
        }
        element.attrs.push(Attr {
            name: atom,
            value,
            value_span,
        });
        true
    }

    fn end_tag(&mut self) {
        let start = self.pos;
        let name_end = self.name_at(self.pos + 2);
        let name = self.lowercase_name(self.pos + 2, name_end, "tag name");
        self.pos = name_end;
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'>') {
            self.pos += 1;
        } else {
            self.error(
                "unclosed-tag",
                Span::new(start, name_end),
                format!("`</{name}` has no `>`"),
            );
        }
        let span = Span::new(start, self.pos);
        if VOID.contains(&&*name) {
            self.warn("void-end-tag", span, format!("`<{name}>` has no end tag"))
                .help = Some(format!("remove `</{name}>`"));
            return;
        }
        let Some(depth) = self.stack.iter().rposition(|o| o.name == name) else {
            self.error("stray-end-tag", span, format!("`</{name}>` doesn't close anything"))
                .help = Some("remove it, or add the start tag it was meant to close".into());
            return;
        };
        // Elements opened after the one this closes were left open.
        while self.stack.len() > depth + 1 {
            let open = self.stack.pop().unwrap();
            let help = format!("add `</{}>` before `</{name}>`", open.name);
            if OPTIONAL_END.contains(&&*open.name) {
                let msg = format!("`<{}>` is closed by `</{name}>`", open.name);
                self.warn("implied-end-tag", open.span, msg).help = Some(help);
            } else {
                let msg = format!("`<{}>` is never closed before `</{name}>`", open.name);
                self.error("unclosed-element", open.span, msg).help = Some(help);
            }
        }
        self.stack.pop();
    }
}

/// Appends what the character reference `&name;` stands for to `out`, or returns false when HTML has no such
/// reference. A number HTML can't use as a character (zero, a surrogate, past the last code point) stands for
/// U+FFFD, and one in 0x80 to 0x9F for the Windows-1252 character there, as browsers read them.
fn decode_entity(name: &str, out: &mut String) -> bool {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                u32::from_str_radix(hex, 16).unwrap_or(u32::MAX)
            }
            None if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) => num.parse().unwrap_or(u32::MAX),
            _ => return false,
        };
        let c = match code {
            0x80..=0x9f => WINDOWS_1252[code as usize - 0x80],
            _ => char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{fffd}'),
        };
        out.push(c);
        return true;
    }
    match crate::entities::ENTITIES.binary_search_by(|(n, _)| n.as_bytes().cmp(name.as_bytes())) {
        Ok(i) => {
            out.push_str(crate::entities::ENTITIES[i].1);
            true
        }
        Err(_) => false,
    }
}

/// What a numeric character reference from 0x80 to 0x9F stands for: Windows-1252's character at that byte, or
/// the C1 control itself where it has none.
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2c6}', '\u{2030}',
    '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}',
    '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}',
    '\u{17e}', '\u{178}',
];

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(s: &str) -> (Markup, Atoms) {
        let mut atoms = Atoms::default();
        let m = parse(SourceId(0), s, &mut atoms);
        (m, atoms)
    }

    /// The tree as `tag(children)` and quoted text, for compact assertions.
    fn shape(m: &Markup, atoms: &Atoms) -> String {
        fn walk(t: &Tree, atoms: &Atoms, id: NodeId, out: &mut String) {
            match &t.node(id).kind {
                NodeKind::Document => {}
                NodeKind::Text(s) => {
                    out.push_str(&format!("{s:?}"));
                    return;
                }
                NodeKind::Element(e) => out.push_str(atoms.name(e.tag)),
            }
            let kids: Vec<_> = t.children(id).collect();
            if !kids.is_empty() {
                out.push('(');
                for (i, k) in kids.into_iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    walk(t, atoms, k, out);
                }
                out.push(')');
            }
        }
        let mut s = String::new();
        walk(&m.tree, atoms, m.tree.root(), &mut s);
        s
    }

    fn codes(m: &Markup) -> Vec<&'static str> {
        m.diagnostics.iter().map(|d| d.code).collect()
    }

    #[test]
    fn parses_elements_attributes_and_text() {
        let (m, atoms) = parse_str(
            r#"<!doctype html><div id="a" class="x  y"><p>Hi &amp; <b>bye</b></p><br><img src="i.png"/></div>"#,
        );
        assert_eq!(shape(&m, &atoms), r#"(div(p("Hi & " b("bye")) br img))"#);
        let div = m.tree.children(m.tree.root()).next().unwrap();
        let e = m.tree.element(div).unwrap();
        assert_eq!(e.id.map(|a| atoms.name(a)), Some("a"));
        assert_eq!(e.classes.iter().map(|&c| atoms.name(c)).collect::<Vec<_>>(), ["x", "y"]);
        assert!(codes(&m).is_empty(), "{:?}", codes(&m));
    }

    #[test]
    fn collects_style_blocks_and_links() {
        let src = "<head><link rel=\"stylesheet\" href=\"a.css\"><style>p { color: red }</style></head>";
        let (m, _) = parse_str(src);
        assert_eq!(m.style_links.len(), 1);
        assert_eq!(m.style_links[0].href, "a.css");
        assert_eq!(m.style_links[0].after_blocks, 0);
        assert_eq!(m.style_blocks.len(), 1);
        let b = &m.style_blocks[0];
        assert_eq!(b.text, "p { color: red }");
        assert_eq!(&src[b.offset as usize..][..1], "p");
        assert!(m.diagnostics.is_empty());
    }

    #[test]
    fn reports_unclosed_and_stray_tags_where_they_are() {
        let (m, atoms) = parse_str("<div><span>a</div></p>");
        assert_eq!(shape(&m, &atoms), r#"(div(span("a")))"#);
        assert_eq!(codes(&m), ["unclosed-element", "stray-end-tag"]);
        assert_eq!(m.diagnostics[0].span, Span::new(5, 11));
        let (m, _) = parse_str("<section><p>x</p>");
        assert_eq!(codes(&m), ["unclosed-element"]);
    }

    #[test]
    fn body_closes_the_head() {
        let (m, atoms) = parse_str("<html><head><title>t</title><head/><body><p>x</p></body></html>");
        assert_eq!(shape(&m, &atoms), r#"(html(head(title("t")) body(p("x"))))"#);
        assert_eq!(codes(&m), ["duplicate-head"]);
        let (m, atoms) = parse_str("<html><head><style></style><body>y</body></html>");
        assert_eq!(shape(&m, &atoms), r#"(html(head(style) body("y")))"#);
        assert!(m.diagnostics.is_empty(), "{:?}", m.diagnostics);
    }

    #[test]
    fn suggests_known_names() {
        let (m, _) = parse_str(r#"<dvi clas="a"></dvi>"#);
        let help: Vec<_> = m.diagnostics.iter().map(|d| d.help.clone().unwrap()).collect();
        assert_eq!(codes(&m), ["unknown-element", "unknown-attribute"]);
        assert_eq!(help[0], "did you mean `<div>`?");
        assert_eq!(help[1], "did you mean `class`?");
    }

    /// Names are looked up once each, but every use of one is told about: an unknown or planned name each time it
    /// appears, the same name as a tag and as an attribute apart, and SVG's capitals kept quiet.
    #[test]
    fn tells_every_use_of_a_name() {
        let (m, atoms) = parse_str(
            r#"<dvi clas="a"></dvi><dvi clas="b" class="c"></dvi><scene style="x"></scene>
               <style></style><scene style="y"></scene><svg viewBox="0 0 1 1"></svg><div title="t" data-x="1"></div>"#,
        );
        assert_eq!(
            codes(&m),
            [
                "unknown-element",
                "unknown-attribute",
                "unknown-element",
                "unknown-attribute",
                "planned-element",
                "planned-element"
            ]
        );
        assert_eq!(m.diagnostics[2].span, Span::new(21, 24));
        let svg = m
            .tree
            .descendants(m.tree.root())
            .find(|&n| m.tree.element(n).is_some_and(|e| atoms.name(e.tag) == "svg"))
            .unwrap();
        let attrs = &m.tree.element(svg).unwrap().attrs;
        assert_eq!(atoms.name(attrs[0].name), "viewbox");
    }

    #[test]
    fn warns_but_reads_sloppy_markup() {
        let (m, atoms) = parse_str("<DIV class=a>x &foo; &amp</DIV>");
        assert_eq!(shape(&m, &atoms), r#"(div("x &foo; &amp"))"#);
        assert_eq!(
            codes(&m),
            [
                "uppercase-name",
                "unquoted-attribute",
                "bad-character-reference",
                "bad-character-reference",
                "uppercase-name"
            ]
        );
    }

    #[test]
    fn reads_left_out_end_tags_as_html_does() {
        let (m, atoms) = parse_str("<ul><li>a<li>b</ul><select><option>red<option>green</select>");
        assert_eq!(
            shape(&m, &atoms),
            r#"(ul(li("a") li("b")) select(option("red") option("green")))"#
        );
        assert!(codes(&m).iter().all(|&c| c == "implied-end-tag"), "{:?}", codes(&m));
        assert_eq!(codes(&m).len(), 4);
        let (m, atoms) = parse_str("<p>one<p>two<div>x</div><dl><dt>t<dd>d</dl>");
        assert_eq!(shape(&m, &atoms), r#"(p("one") p("two") div("x") dl(dt("t") dd("d")))"#);
        let (m, atoms) = parse_str("<table><tr><td>1<td>2<tr><td>3</table>");
        assert_eq!(shape(&m, &atoms), r#"(table(tr(td("1") td("2")) tr(td("3"))))"#);
        // An item in a nested list stays in it, and other elements left open are still errors.
        let (m, atoms) = parse_str("<ul><li>a<ul><li>b</ul></li></ul><div><span>x</div>");
        assert_eq!(shape(&m, &atoms), r#"(ul(li("a" ul(li("b")))) div(span("x")))"#);
        assert_eq!(codes(&m), ["implied-end-tag", "unclosed-element"]);
    }

    #[test]
    fn decodes_every_named_and_numeric_reference() {
        let (m, atoms) =
            parse_str("<p>a&ZeroWidthSpace;b &NotEqualTilde; &bsol;&quot; &#x41;&#66; &#128; &#0; &#xD800;</p>");
        assert_eq!(shape(&m, &atoms), r#"(p("a\u{200b}b ≂\u{338} \\\" AB € � �"))"#);
        assert!(codes(&m).is_empty());
        // Names are matched exactly, case and all.
        let (m, _) = parse_str("<p>&zerowidthspace; &#; &#x;</p>");
        assert_eq!(codes(&m), ["bad-character-reference"; 3]);
    }
}

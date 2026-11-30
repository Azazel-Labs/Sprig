# Sprig design

Sprig is a UI system that is fast first, written by agents as much as by people, and styled with the parts of HTML
and CSS we can make run fast. It runs in native apps, inside game engines, and in the browser.

## Goals

- **Fast.** A frame where nothing changed costs nothing. A change costs work in proportion to what it touched, not to
  the size of the tree. Steady state allocates nothing per frame.
- **Agent-authored.** Agents already write HTML and CSS well, so Sprig reads markup and style sheets that look like
  them. Everything Sprig doesn't support is a diagnostic with a line and column, never silently ignored, so an agent
  learns the subset by being told.
- **Familiar, not compatible.** Where Sprig supports a CSS property, it means what CSS means. Sprig supports a
  property only when it can be computed, laid out and painted without a slow path.
- **Live.** Edit a file and the running UI updates in place, keeping scroll positions, input values and script
  state.
- **Scriptable.** Behavior lives in scripts that talk to the UI through a small message protocol, so the scripting
  language can change without touching the core.
- **Everywhere.** The core is headless Rust with no windowing or GPU dependency. Backends and hosts are separate
  crates: wgpu for native and WebGPU, a C ABI for engines, a CPU reference renderer for tests.

## Non-goals

- Web compatibility. No JavaScript DOM API, no quirks, no floats, no `display: table`, no arbitrary selectors.
- An editor. Agents and text editors write the source; Sprig renders it and reports what it couldn't use.

## Pipeline

```
 .html / .css  ──parse──▶  node arena  ──style──▶  computed styles  ──layout──▶  boxes  ──paint──▶  display list
   (sprig-dom,             (sprig-dom)  (sprig-style)                (sprig-layout)       (sprig-paint)       │
    sprig-style)                                                                                            ▼
                                                                                         wgpu (sprig-wgpu) or the
                                                                                         CPU reference (sprig-paint)
```

Each stage keeps its output and a dirty bit per node. A change to a class marks style dirty on the nodes the change
can match; a style change that alters geometry marks layout dirty up to the nearest layout boundary; anything that
moves or repaints marks paint dirty. A frame runs only the stages with dirty nodes, only over those nodes.

## Where each piece comes from

| Piece | Source | How |
|---|---|---|
| Node tree, events, invalidation | slate-rs (ideas) | Re-implemented as a generational arena with dirty bits; slate-rs's `Reply` deferred effects and snapshot-then-route event handling carry over. Its `Rc<RefCell>` tree and compile-time `ui!` macro don't. |
| Layout | [taffy](https://github.com/DioxusLabs/taffy) | CSS block, flexbox and grid, already fast, tested against browsers, with its own layout cache. Writing our own would be months for a worse result. |
| Shaping and glyphs | Glyphux | HarfRust shaping, bidi and line breaking through `glyphux-gpu`; MSDF glyphs from its atlas on the GPU. Sprig adds what UI text needs on top: caret, selection, ellipsis, a shaping cache, atlas pinning, and a small-size path for crisp body text. |
| Analytic antialiasing | rtvr (shapers) | The trapezoid-CDF coverage math, the Jacobian clamp and the rounded-rect, border and dash evaluators move into a UI-specific paint layer with compact instances, y-down coordinates, retained per-node instance ranges and a clip stack that intersects. rtvr itself is too heavy (256-byte instances, full re-record each frame) to use as-is. |
| CPU reference renderer | rtvr, Speedline (method) | A CPU rasterizer that paints the display list exactly; GPU output is image-compared against it, and agents get deterministic PNGs from it. |
| Animated vector content | Speedline | A `<scene src="card.pvs">` element: Speedline runs the scene's timelines, state graphs and bindings, and its prepared frames are drawn into the element's box. |

## The subset

The tables below are the whole of v0. Anything else is reported. `sprig spec` prints what the current build
supports, with each planned feature's milestone, and is the authority when it and these tables differ.

### Markup

An HTML-shaped document: elements, attributes, text, comments. Tags are lowercase; every non-void element is
closed; attributes are quoted. That's stricter than HTML on purpose: an agent's mistake is reported where it is,
instead of being repaired into a different tree.

| Elements | Meaning |
|---|---|
| `div`, `section`, `header`, `footer`, `nav`, `main`, `aside`, `article` | Block containers (the names are for people and selectors; they behave the same) |
| `span`, `b`, `i`, `strong`, `em` | Inline text runs |
| `p`, `h1`–`h6`, `label` | Text blocks |
| `button` | A focusable, clickable container |
| `img` | An image (`src`) |
| `input`, `textarea` | Text entry (M3) |
| `scene` | A Speedline `.pvs` scene (M5) |

Attributes: `id`, `class`, `style` (declarations), `src`, `alt`, `value`, `placeholder`, `disabled`, `hidden`,
`data-*` (for scripts and selectors), and `on<event>` naming a script handler.

### Selectors

Type, `.class`, `#id`, `*`, `[attr]` and `[attr=value]`, compound selectors (`button.primary`), descendant (`a b`) and
child (`a > b`) combinators, selector lists, and the pseudo-classes `:hover`, `:active`, `:focus`, `:disabled`,
`:first-child`, `:last-child`. No sibling combinators or `:nth-*` in v0: they make one change dirty arbitrarily many
nodes.

### Properties

| Group | Properties |
|---|---|
| Box | `display` (`block`, `flex`, `grid`, `none`), `position` (`relative`, `absolute`), `inset`, `top`/`right`/`bottom`/`left`, `width`, `height`, `min-*`, `max-*`, `aspect-ratio`, `box-sizing`, `overflow` (`visible`, `hidden`, `scroll`) |
| Spacing | `margin`, `padding`, and their sides; `gap`, `row-gap`, `column-gap` |
| Flex | `flex`, `flex-direction`, `flex-wrap`, `flex-grow`, `flex-shrink`, `flex-basis`, `justify-content`, `align-items`, `align-self`, `align-content` |
| Grid | `grid-template-columns`, `grid-template-rows`, `grid-column`, `grid-row`, `grid-auto-flow` |
| Paint | `background` / `background-color`, `linear-gradient()`, `radial-gradient()`, `border`, `border-width`/`-color`/`-style` (`solid`, `dashed`) per side, `border-radius` per corner, `box-shadow` (outer and inset), `opacity`, `color` |
| Text | `font-family`, `font-size`, `font-weight`, `font-style`, `line-height`, `text-align`, `letter-spacing`, `white-space` (`normal`, `nowrap`, `pre`), `text-overflow: ellipsis` |
| Motion | `transform` (2D: `translate`, `scale`, `rotate`), `transition` on `opacity`, `transform`, colors and lengths |
| Misc | `cursor`, `pointer-events`, `z-index`, `visibility` |

Values: `px`, `%`, `em`, `rem`, `vw`/`vh`, `fr` (grid), `auto`, numbers; colors as `#rgb`, `#rrggbb(aa)`, `rgb()`,
`rgba()`, `hsl()` and named colors; `var(--name, fallback)` and custom properties for theme tokens. `calc()` comes
later, if layout can do it without a slow path.

Not in v0: `filter`, `backdrop-filter`, `mask`, `clip-path`, 3D transforms, `float`, `display: inline-block` /
`table`, `@media` (except a later `width` query), `@keyframes` (transitions first), `!important`.

## Performance rules

- **Unchanged frame: no work.** No style, layout, paint or upload runs when nothing is dirty; the host presents the
  last frame or doesn't redraw at all.
- **Computed style is a compact struct**, not a property map. Selector matching runs only on style-dirty nodes, with
  rules bucketed by their rightmost id, class and tag.
- **Layout is incremental.** taffy caches per node; Sprig marks only dirty nodes, and text is measured from a
  shaping cache keyed by (text, font, size, width).
- **Paint is retained.** Each node owns a range of GPU instances; repainting a node patches its range. Batching may
  reorder items that don't overlap, so boxes and text don't alternate draw calls.
- **Measured in CI.** Budgets are checked by benchmarks on CI runners (never on a developer machine): restyle,
  relayout and repaint of a 10,000-node tree, and the cost of an unchanged frame.

## Live update

A host watches the source files. When one changes, Sprig parses it again and diffs the new tree against the live one,
matching elements by `id`, then by tag and position among siblings. Matched nodes keep their state (scroll offset,
focus, input value, script-side state); only the attributes, styles and text that differ are applied, so dirty bits
cover exactly the change. A parse error leaves the live UI as it was and reports the error.

## Scripting

Scripts don't touch the tree directly. They receive events (`click`, `input`, `key`, custom) with the target's id and
data, and answer with mutations: set text, set or toggle a class, set an attribute, set a custom property, add or
remove elements from a template. The same protocol serves an embedded language, Rust callbacks, an engine's own
scripting, and an agent driving the UI over a socket or MCP.

The language is chosen after the prototype, by measurement; candidates are TypeScript/JavaScript (what agents write
best), Luau (fast, sandboxed, built for game UI) and WASM modules.

## Agent tooling

- `sprig render page.html --size 800x600 -o page.png`: a deterministic PNG from the CPU reference renderer.
- `sprig check page.html`: diagnostics as text or JSON, each with a file, line, column, and what to use instead.
- `sprig dump page.html`: the node tree with computed styles and laid-out boxes, for checking layout without pixels.
- `sprig spec`: the supported subset as JSON, so an agent can look up a property before using it.

## Milestones

| | Scope |
|---|---|
| **M0** | Headless pipeline: markup and CSS parsing with diagnostics, cascade, taffy layout, display list (fills, gradients, borders, box shadows, clips, opacity layers), CPU reference renderer, text through Glyphux; `sprig render`, `check`, `dump`, `spec`. |
| **M1** | wgpu renderer with analytic AA and Glyphux MSDF text, image-compared against the CPU reference; a winit host with live reload. |
| **M2** | Input: hit testing, hover/active/focus, keyboard navigation, events; the script protocol and a first language. |
| **M3** | Scrolling, transitions, text entry (caret, selection, IME). |
| **M4** | Hosts: C ABI, Godot and Unreal plugins sharing the engine's GPU device, wasm/WebGPU. |
| **M5** | `<scene>`: Speedline scenes as elements. |

## Status

M0 works end to end: `sprig render examples/dashboard.html` draws the page through every stage. Where it differs
from a browser today:

- **Every frame runs every stage.** The dirty bits exist in the tree but nothing reads them yet; incremental style,
  layout and paint come with the live host in M1.
- **Inline elements are text runs.** `span`, `b`, `code` and the rest color and restyle their text and paint their
  backgrounds and borders line by line, but their padding, borders and margins don't move the text. `display:
  inline` on anything else makes it block-level.
- **Absolute positioning is relative to the parent box**, not the nearest positioned ancestor (taffy's model).
- **No `<body>`, no body margin.** A fragment without `<html>` and `<body>` is laid out as written, so the UA's
  `body { margin: 8px }` doesn't apply to it.
- **Text is painted by the CPU rasterizer** with no hinting or gamma adjustment, so small text is a little lighter
  than a browser's.

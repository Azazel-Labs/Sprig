# Using Sprig

Everything about building with Sprig: its tools, what it supports, its Rust API, embedding it from C, and how
it is checked against the browser and measured. The [README](../README.md) has the overview, and
[design.md](design.md) the plan and what differs from a browser.

## The `sprig` command

```
sprig render page.html [-o page.png] [--size WxH|Wxauto] [--scale N]   draw the page to a PNG (--gpu: on the GPU,
                                                                       --time S: S seconds into its animations;
                                                                       editor.rs and the other Rust samples too;
                                                                       --overdraw: a heat map of GPU overdraw)
sprig view   page.html [--size WxH] [--renderer auto|gpu|software]                                    a live window that reloads as you edit
sprig view   im.rs | widgets.rs | both.rs | editor.rs | gallery.rs |  the samples built from Rust, in a window as an
             table.rs
                                                                       app runs them (--fps: rate in the title,
                                                                       --no-vsync: uncapped)
sprig record page.html -o clip.webp [--do "move #play; click"]         play the page as a user would (glide the
                                                                       pointer, click, drag, type, keys, scroll)
                                                                       and write an animated WebP of it
                                                                       (--script FILE: steps a line; --gpu;
                                                                       targets: #id, x y or "Button text";
                                                                       resize W H S lays the page out again
                                                                       at a new size inside the clip;
                                                                       key Ctrl+Shift+W opens the inspector)
sprig capture page.html | hud.rs | frame.sprigcap [-o frame.sprigcap] what a frame cost and why: the update's stage
                                                                       times, paint path and fallback reasons, the
                                                                       findings (what to change, costliest first),
                                                                       the costliest draws (--draw N, --pixel X Y,
                                                                       --png, --heat, --gpu-time, --frames N)
sprig check  page.html [--json]                                        report every problem; exit 1 on errors
                                                                       (--browser on render, check and dump, experimental: read a
                                                                       page written for browsers, as the Browser component does)
sprig dump   page.html [--json]                                        the laid-out boxes and text
sprig playground [--port N] [--no-open]                                edit a page in a browser and see it drawn as you type
                                                                       (--export DIR: as a static site, drawn in the browser)
sprig spec                                                             the supported subset, as JSON
```

`sprig view --renderer software --event-driven page.html` draws and presents CPU pixels without creating a
GPU device. The default `auto` tries the GPU and falls back to software on initialization failure; `gpu`
requires the GPU backend. Both support the inspector and either threading mode. Every `window` has the CPU
renderer as its fallback, also taken where the only adapter is a CPU standing in for a GPU (WARP, lavapipe,
llvmpipe), which spends minutes compiling the paint shader. Rust apps enable `window-software` instead for a window
without wgpu. See
[native renderer selection](input.md#native-renderer-selection) for limitations.

In VS Code, the Sprig folder's tasks (`.vscode/tasks.json`) run these samples in release builds: pick one with
"Sprig: run a sample", capped at the display's refresh or uncapped.

Press **Ctrl+Shift+W** in `sprig view` (markup or Rust samples) to open the widget inspector. Pick an element or
select it in the tree to see its box, attributes, computed properties, original markup location and diagnostics.
Markup locations survive template insertion and cloning. Widgets built in code show the line that built them
and the containers around them: Rust's widgets and `ui!` record it themselves, C passes `SPRIG_HERE` (see
[code sites](inspector.md#where-code-built-a-widget)).
Open **Cascade** for selected/overridden longhands, variable resolution, importance, selector specificity,
layers and stylesheet locations. Enter a property to follow inheritance with selectable ancestor links.
Ancestors/defaults are optional in the full list; Refresh inspects pending edits without
updating the page. This explains base styles. Open **Motion** for live animation clocks, resolved keyframes and
source locations, sampled values, interrupted transition endpoints and effect ramps. It follows clock-only
frames without updating the inspected page. While open, it captures up to 32 new transition records with
applied before/after declaration sources; see [inspection](inspector.md) for contracts and limits.
Event history retains the last 128 input outcomes and animation/transition notifications across updates, with Pause, Clear,
a selected-element filter and clickable targets. It leaves application event logging unchanged. Escape or
Close closes the panel. Drag its title bar (or press Float) to float it as a window that moves by its bar and
sizes by its corner; Dock puts it back on the right edge.
The CLI enables its `inspector` feature by default; build it with `--no-default-features` to omit the inspector.
Embedded Rust window apps opt in with `sprig-ui` features `window,inspector`; shipping builds can leave it out.
C hosts build `sprig-capi` with `--features inspector`, enable it per document, and draw its separate overlay
through their usual render core. The Lumina development sample wires this up; see [engine integration](engines.md#development-inspector).
The [Godot sample](../examples/godot/README.md#development-inspector) also supports the shortcut on GPU and CPU;
build it with `--no-default-features` to exclude its inspector. The
[Unreal sample](../examples/unreal/README.md#development-inspector) includes it in non-Shipping builds and excludes
it automatically from Shipping.

## Playground

`sprig playground` serves a page on `http://127.0.0.1:8642/` and opens it in your browser: markup on one side,
Sprig's drawing of it on the other, redrawn as you type, with every diagnostic under the editor (click one to
select its source). The menu holds the pages in [`examples/`](../examples), with their linked style sheets
inlined so you can edit them too; edits are kept in the browser per sample until you press Reset. It draws on
the GPU when there is one (tick CPU for the reference renderer), at the browser's pixel ratio, and shows how
long layout and drawing took. The server reads no files and only answers to this machine. Sprig draws every
frame, as a game's or an app's UI does: animations run with the clock from when the markup loads, and a frame
that changes nothing is an update with nothing to do. Hide code gives the drawing the whole width, to try a
sample's UI rather than read it (a link with `?hide-code`, such as `…/Sprig/?hide-code#hud.rs`, opens it so), and
Full screen shows the drawing alone on the whole screen.

The editor is [Monaco](https://microsoft.github.io/monaco-editor/), loaded from a CDN (the page keeps a plain
text box without it): HTML and CSS are highlighted, and completions and hovers come from `sprig spec`, so they
offer what Sprig supports: its elements and attributes, its properties in style sheets and `style` attributes,
each property's keywords, and the page's own custom properties. Diagnostics show as squiggles too.

Some samples come with Rust, shown in read-only tabs over the markup: the effects page shows the source of the
effects it names (lightning, and two small ones written for it in [`examples/rust/`](../examples/rust): `orbit` and
`sparkle`), and three samples are Rust apps with no markup at all, each starting from an empty
`Document::new()`: an immediate-mode party and settings panel ([`im_demo.rs`](../examples/rust/im_demo.rs), with
`sprig::im`), a quest board built once with the `ui!` macro ([`widgets_demo.rs`](../examples/rust/widgets_demo.rs),
with `sprig::widgets`), which hands the page its own style sheet from Rust, and both on one page
([`menu_demo.rs`](../examples/rust/menu_demo.rs)): a game menu in widgets under an immediate-mode debug overlay that
shows what each costs a frame and writes the menu's values. The web playground runs the apps
every frame, so you can click, type and drag their windows there; the local server draws them as a still. An
address like `#effects.html/orbit.rs` opens a sample at one of its tabs.

Tick **Compare with browser** to see the same markup as your browser draws it in a third pane, scrolled along
with Sprig's. Font names Sprig draws with its built-in Inter (`sans-serif`, `system-ui`, `Segoe UI`, `Arial` and
the like) stand for Inter there too, so the two differ by what each engine does, not by which fonts you have.
Tick **System fonts** to have both draw with the fonts installed on your machine instead.

`sprig playground --export DIR` writes the same page as a static site that draws in the browser instead: put
`sprig_web.js` and `sprig_web_bg.wasm` beside its `index.html`, built with
`cargo build --release -p sprig-web --target wasm32-unknown-unknown` and then
`wasm-bindgen --target web --out-dir DIR target/wasm32-unknown-unknown/release/sprig_web.wasm`. That's the
[published playground](https://azazel-labs.github.io/Sprig/), which [`pages.yml`](../.github/workflows/pages.yml)
builds and deploys on every push to main (with `sprig_host.js`, which the export writes beside `index.html`). It
runs Sprig as a game or an app would: one page kept between frames and brought up to date with what changed,
drawn by the GPU renderer with WebGPU where the browser has it (on the CPU where not), in a worker that owns the
canvas (see below). Until its first frame the pane says how Sprig's start is going: the WebAssembly's
download, with its size, then compiling the shaders (or starting the CPU renderer, where there's no WebGPU
adapter). The status line ends with the renderer and where it runs, such as `WebGPU · worker`; its fps
is how often frames are presented. Add `?main-thread` to the address to run Sprig in the page instead, to
compare. The status line shows layout and draw, Sprig's time on the CPU (draw records and submits the GPU's
work), and with WebGPU `gpu`, what the GPU itself took for a frame, from the start of its first render pass to
the end of its last, by timestamp queries (Chrome rounds them to 0.1 ms), in the worker as in the page. It's
read back without waiting, so it's a frame or a few behind. Where the browser has no timestamp queries it shows
`gpu latency` instead: from submitting a frame to the GPU saying it's done, which takes in whatever waited ahead
of it. The HUD sample's Performance panel shows the same GPU time. A host that draws with
`sprig::gpu::Renderer` itself can time its frames the same way, with `Renderer::set_gpu_timing` and
`Renderer::gpu_time` (or `Renderer::gpu_frame_time`, which also times each render pass: the frame's target,
each layer target, each backdrop filter pass), on a device made with `wgpu::Features::TIMESTAMP_QUERY`. The **Gameplay in JavaScript**
sample (`examples/gameplay.html`, with `gameplay.js` in a tab) is a small game whose logic runs on the page's
thread and changes the page only with edits.

The web playground has Sprig's inspector too, the one `sprig view` and `sprig record` open with Ctrl+Shift+W:
press **Inspector** in the toolbar, or **Alt+Shift+W**, the web's key for it, anywhere on the page. Browsers on
Windows and Linux keep Ctrl+Shift+W to close the window, so the page never sees it there; it works where the browser
passes it on (macOS, and Full screen, where the playground asks for the W key with the Keyboard Lock API). Sprig
draws the panel itself, in a canvas over the drawing, in the worker or in the page and with WebGPU or the CPU: the
outline, each element's box, attributes and computed style, the cascade, motion, events, frame captures and the
page's problems. It opens picking: point at the page to select what's there, click to keep it, Escape stops
picking and a second Escape closes it. Edit the markup with it open and it stays on the element you picked. A
code site you click in it shows in the playground (a markup location is selected in the editor, a Rust one opens
its tab at the line); a browser can't open your editor, so any other site is named in the status line's tooltip.

`check` is made for the edit loop:

```
card.css:4:3: error[unknown-property]: `colr` isn't a property Sprig knows
  4 |   colr: #333;
    |   ^^^^
  help: did you mean `color`?
card.css:5:3: warning[unsupported-property]: `table-layout` isn't supported and is ignored
  5 |   table-layout: fixed;
    |   ^^^^^^^^^^^^
  help: tables aren't supported; use display: grid
card.css:9:3: warning[planned-property]: `animation` is planned for M3 and ignored until then
  9 |   animation: pulse 2s infinite;
    |   ^^^^^^^^^
card.html: 1 error, 2 warnings
```

Unknown properties, invalid values and malformed markup are errors. CSS that Sprig will support but hasn't built yet
is a warning naming its milestone; CSS it won't support is a warning saying what to use instead.

### Sprig in a worker, with edits from the page

In the web playground Sprig runs in a dedicated worker: style, layout, paint and the GPU's submissions all happen
off the browser's main thread, so gameplay or page script there only forwards input and submits edits. The page
hands the worker its canvas (`transferControlToOffscreen`); the worker gets WebGPU from its own `navigator.gpu`,
or draws the CPU renderer's pixels into the canvas's 2D context, and draws every display frame. The playground's
Rust samples (the HUD, the immediate-mode and widgets apps) run inside the worker with their page, as their
gameplay compiled into Sprig. Where a browser can't hand a worker a canvas (no `OffscreenCanvas`, module workers
or `transferControlToOffscreen`), the same code runs in the page.

The page talks to Sprig in messages, `sprig_web::protocol::Message`: the page to load, the pane's size, pointer
(with pressure and tilt), wheel, key, text, input-method and gamepad input, the clipboard's text, settings, and
edits. Each is one string: a tag, then its fields, each after U+001F; text escapes U+001B as U+001B `0` and U+001F
as U+001B `1`. `Message::encode` and `Message::decode` write and read them from Rust. The edits are:

| Message | What it does |
|---|---|
| `edit␟seq␟text␟target␟text` | Replaces the element's text, or gives one with none some |
| `edit␟seq␟class␟target␟name␟1` | Adds a class (`0` removes it, `t` toggles it) |
| `edit␟seq␟style␟target␟property␟value` | Sets one property in the `style` attribute; an empty value removes it |
| `edit␟seq␟insert␟parent␟html` | Puts the markup after the parent's last child (markup making one element is parsed once and copied after that) |
| `edit␟seq␟remove␟target` | Takes the node out |

(␟ stands for U+001F.) The inspector has two more: `inspector␟1` opens it (`0` closes it), and `scroll␟x␟y`
says how far the pane showing the page is scrolled, for the inspector's overlay. A target is `#id` or a handle,
`@` and a number, which an insert answers with. With a `seq` other than 0, Sprig answers
`{"edit":seq,"handle":"@…"}` (the handle is `null` but for an insert); a failed edit answers
`{"edit":seq,"error":"…"}` whatever its `seq`. In the playground, a sample's `.js` tab runs on the page's thread
with `ui` in reach; from `examples/gameplay.js`:

```js
ui.every(700, async () => {
  score += hit;
  ui.setText("#score", String(score));
  ui.setStyle("#health-fill", "width", health + "%");
  ui.setClass("#health", "low", health < 30);
  // The handle names the copy the insert made.
  const entry = await ui.insert("#log", "<li>…</li>");
  ui.setText(entry, `${foe} takes ${hit}`);
});
ui.onActivate("pause", () => ui.toggleClass("#arena", "paused"));
```

Underneath, each call is one message posted to the worker, as `enc("edit", 0, "text", "#score", "12")` writes
it in the playground's page. Answers from the worker come after the browser has acted on an event, so the page
decides some things alone: it cancels the keys a page acts on (Tab, Enter, Escape, arrows, Home, End, Page Up
and Down, Backspace, Delete, and Ctrl or Cmd with A, Z or Y) and leaves the browser's shortcuts to it, shows a
drag's drop effect as the previous answer said, and puts copied text on the clipboard with the async clipboard
API once the answer comes.

## What it supports

- **Markup:** an HTML-shaped document with lowercase tags, closed elements and quoted attributes. It's stricter than
  HTML so that a mistake is reported where it is. End tags HTML lets a page leave out (`li`, `option`, `p`, `dt`,
  `dd`, `tr`, `td`, `th`) are read as HTML reads them, so `<li>a<li>b` is two items, with a warning. Block containers (`div`, `section`, `header`, `nav`, `main`, …),
  text (`p`, `pre`, `h1`–`h6`, `span`, `b`, `i`, `code`, `a`, `br`, …), lists, `button`, `input`, `canvas` (where your engine
  draws, see below), `<style>`, `<link rel="stylesheet">` and `style` attributes.
- **Selectors:** type, class, id, universal and attribute selectors, compounds, descendant, child and sibling (`+`, `~`) combinators,
  and `:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, `:disabled`, `:enabled`, `:placeholder-shown`, `:first-child`,
  `:last-child`, `:only-child`, `:nth-child(2n+1)`, `:nth-last-child()`, `:nth-of-type()`, `:nth-last-of-type()`,
  `:first-of-type`, `:last-of-type`, `:only-of-type`, `:root`, and inherited `:lang()` language ranges; and for one of up to eight users (players at one screen), `:hover-by(n)`,
  `:active-by(n)`, `:focus-by(n)`, `:focus-visible-by(n)` and `:focus-within-by(n)`. `:not()`, `:is()` and
  `:where()` take complex-selector lists, including nested functions and combinators; `:where()` adds no specificity.
  `:nth-child()` and `:nth-last-child()` accept `of S` complex-selector filters, for example
  `:nth-child(even of :not([hidden]))` to stripe only visible rows. `:has()` styles an element by what's inside or
  after it: `.card:has(> img)`, `form:has(input:invalid)`, `li:has(+ li.active)`.
  All six attribute value operators accept ASCII-insensitive `i` and exact `s` flags. Unflagged values follow
  HTML defaults (including `dir`, `lang` and `type`); SVG defaults are case-sensitive.
  `::before` and `::after`
  generate boxes from `content` (strings, `attr()`, quotation tokens and counters), laid out and styled like a first and last child.
  `<q>` supplies quotation marks; inherited `quotes` accepts explicit pairs, `none`, or language-aware `auto`
  from pinned CLDR data. See [quotation marks](quotes.md).
  `counter-reset`, `counter-increment`, `counter-set`, `counter()` and `counters()` support scoped numbering,
  including reversed starts and built-in decimal/alphabetic/Roman styles. The local development checkout also
  supports all five string `symbols()` systems and named `@counter-style` rules with additive systems,
  `extends`, ranges, fallback, signs and marker punctuation, plus all 55 published predefined numbering names.
  [Predefined styles](predefined-counters.md) lists supported languages, ranges and browser differences.
  Padding, speech and newer draft styles remain missing. See [counters](counters.md).
- **Native lists (local work under validation):** list-item display types, HTML numbering hints, scoped
  counters, `::marker`, inside/outside placement, `list-style` and its type/position/image longhands.
  URL images fall back to text until loaded; gradients use the CSS Lists draft's one-em default size.
  Marker text paint transitions/keyframes and nested `::before::marker` / `::after::marker` work. See [status and browser differences](lists.md).
- **Layout:** `display: block | flow-root | flex | grid | inline-block | inline-flex | inline-grid | none` (inline boxes sit on their line's baseline), sizes (with `fit-content` and `stretch`) and limits, `box-sizing`, margins, padding, gaps, every
  flex and alignment property (with `safe` and `unsafe`, and `flex-wrap: balance` with `flex-line-count`), `order` for flex and grid items, grid templates with `repeat()`, `minmax()` and `fr`, named lines and areas (`grid-template-areas`, `grid-template`,
  `grid-area`), implicit track sizes, line placement and spans, `direction: ltr | rtl` (and the `dir` attribute: rows,
  grid columns and start/end alignment mirror; the containing block sets the paragraph's base direction for Unicode bidi reordering),
  logical properties (`margin-inline`, `padding-block`, `inset-inline-start`, `border-inline-end`, `inline-size`,
  `border-start-end-radius` and the rest), whose inline sides follow `direction`,
  `position: static | relative | absolute | fixed` (an absolute box against its nearest positioned ancestor, a fixed
  one against the viewport, unless a transform holds it) with `z-index` and stacking contexts, `overflow`, `float: left | right` and `clear` (blocks and formatting contexts
  go around floats, and text wraps around them), `contain: layout | paint | style | size | inline-size | content | strict` (size containment sizes a box as if it were empty in those axes, then lays its content out in that size), and `container-type: size | inline-size`, `container-name` and the `container` shorthand, which make a box a query container for `@container` (with style containment and size containment in the axes it answers). A change inside an absolutely positioned box with a set width and
  height lays out that box alone, however much else the page holds. A scroll container (`overflow: scroll` or `auto`) scrolls by
  rewriting one GPU transform, however much it holds, and hit testing follows it; only the children near its view
  are drawn. Its scrollbars overlay its content and a mouse drags them (`scrollbar-width: auto | thin | none`,
  `scrollbar-color`). A `VirtualList` shows a list
  of any length with a screenful of rows, reused as it scrolls (see below).
- **Paint:** colors (hex, named, `rgb()`, `hsl()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()`, `color()`, `color-mix()` and relative colors such as `oklch(from var(--brand) calc(l + 0.1) c h)`, drawn in sRGB: wider colors are gamut mapped into it), `linear-gradient()`, `radial-gradient()` (sized by an extent keyword, a circle's radius or an ellipse's two
  radii, such as `ellipse 70% 45% at 50% 30%`) and `conic-gradient()` and their `repeating-` forms, in as many background layers as you
  like, each tiled by its own `background-size`, `-position` and `-repeat` (including `space` for equal gaps
  between whole copies; images and gradients use one draw per layer), borders per side
  (solid, dashed, dotted, double, groove, ridge, inset, outset), radii per corner, outer and inset `box-shadow`, `outline` and `outline-offset`, `opacity`,
  `visibility`. `opacity` multiplies the alpha of what an element draws, with no offscreen pass; `isolation: isolate`
  composites it as one layer instead, as a browser does. On an inline element (a `span` in a paragraph) it fades
  its text, decorations, line fragments, the inline elements in it and the boxes it holds, still or animated. What
  such an element can't use (a transform, a size, a filter, a clip path or mask, `isolation`, relative insets)
  `sprig check` reports; make it `display: inline-block` to give it a box. `filter` (blur, drop shadows, and the color functions, run
  together as one matrix) draws into a pass the size of the element, a blur in two more (a big blur, four pixels or more, in four, at
  a fraction of the size, animated or not). `backdrop-filter` runs the
  same functions over all that's under an element (frosted glass): the page, game canvases and the engine's frame.
- **Transforms:** `transform` with `translate`, `scale`, `rotate`, `skew` (and their X and Y forms) and `matrix()`,
  `transform-origin`, and the `translate`, `rotate` and `scale` properties, which apply before `transform` and
  animate on their own. Edges stay antialiased at any angle, hit testing follows them, and changing one moves
  everything inside by rewriting one GPU record. `Document::set_translate` moves a box from the host, before its
  own `transform`, without restyling or laying out anything: what places or animates many boxes every frame
  moves them this way.
- **3D transforms:** `translateZ`, `translate3d`, `scaleZ`, `scale3d`, `rotateX`, `rotateY`, `rotate3d`,
  `perspective()` and `matrix3d()`, seen through the parent's `perspective` and `perspective-origin`, with
  `backface-visibility`. A box turned off the page is drawn through the projection itself: each pixel is taken
  back to the box, so edges, text, gradients and images stay sharp and perspective-correct at every depth, and
  only what's in front of the eye shows. Hit testing goes back through the same projection, and changing the
  transform (a card flip) rewrites one GPU record. A box holding a `filter`, `backdrop-filter`, `clip-path`,
  canvas or effect is drawn flat into a layer first and the layer lands where the projection puts it. Each box
  is flattened into its parent (`transform-style: flat`) unless the parent has `transform-style: preserve-3d`:
  then its boxes share one 3D space with it, drawn back to front and cut where they cross (a cube, cards passing
  through each other), and hit in that order. The line where two planes cross is antialiased; a plane's pieces
  meet with no seam, see-through ones included. Overflow other than `visible`, opacity below 1, `filter`,
  `clip-path`, `mask` or `isolation: isolate` on it flatten it again. A change in a 3D scene sorts and draws
  that scene again (the rest of the page patches as usual), so a turning cube costs its own planes each frame,
  not a build of the page, in a scrolling list's row too; rows and lines added and taken out beside scenes, or
  holding them, are spliced in as on any page. See `examples/library.html`, a cover flow,
  and `examples/cube-3d.html`.
- **Transitions:** `transition` and its longhands (`-property`, `-duration`, `-delay`, `-timing-function` with
  the named easings, `cubic-bezier()`, `steps()` and `linear()`, `-behavior`) on `color` (text that inherits it follows),
  `-webkit-text-fill-color`, `-webkit-text-stroke-color`, `background-color`, `border-color`, `opacity`, `transform`,
  `box-shadow`, `border-radius`, `filter`, `backdrop-filter` and `text-shadow`. Border-color longhands have independent
  clocks, delays, keyframes and events; corner-radius longhands do too. Shorthands keep one timing-list position.
  Corners are sampled together before overlap reduction; elliptical radius pairs remain unsupported.
  `-webkit-text-stroke-width` and `nav-up/right/down/left` also animate discretely; transitions require
  `allow-discrete`. Width switches repaint text; routes are sampled during input. Incompatible shadow/filter
  pairs also transition with `allow-discrete`. For eligible GPU tracks, a clock-only frame uploads four bytes, plus 64 for each transform
  that moved. Filters retain their passes; color matrices and combined blur functions also update their parameter
  records. The same properties animate with keyframes, including on `::before` and `::after`.
  Animated corners also update clipped images, border seam fills, host canvases and custom effects.
  Transforms with the same functions in the same order mix
  function by function (a turn of 720deg turns twice); others mix as matrices, turning the short way. One turned
  back halfway returns from where it is, as quickly as it came (CSS's reversing rules).
  Layout properties transition and animate too: `width`, `height`, `min-`/`max-width`/`height`, `top`/`right`/
  `bottom`/`left` (and `inset`), `margin`, `padding`, `row-gap`/`column-gap` (and `gap`), `flex-basis`,
  `flex-grow` and `flex-shrink`, by their own or logical names (`inline-size`, `padding-inline`, `margin-block`,
  …). Each frame they move, the page lays out again at the sampled values, so parents and siblings follow (`examples/leaderboard.html` slides rows to new places with `top`).
  Lengths and percentages mix as a linear `calc()` (a percentage keeps following its container); `em`, `rem`
  and viewport units resolve when the value changes; `auto` and other keywords switch halfway, in transitions
  only with `allow-discrete`. `font-size` transitions and animates too: each
  frame restyles the element at its size of the time, so its `em` lengths, its text and the sizes its children
  inherit follow, and the page lays out again. `letter-spacing` doesn't animate; naming it, or any other property
  not listed here, in `transition-property` or a keyframe is a warning.
  Custom properties registered with `@property` (below) transition and animate by their syntax: lengths,
  percentages, numbers, integers, angles, times, resolutions and colors interpolate (lists item by item), and
  every declaration that reads one with `var()` follows, a gradient's stops and angle included. Each update
  restyles the elements whose values moved (and what inherits from them), so they cost a restyle a frame while
  they run and nothing once they stop. Keywords, and a length against a percentage, switch halfway, in
  transitions only with `allow-discrete`. Keyframes animate unregistered custom properties too, switching
  halfway; unregistered ones transition only as a custom effect's inputs. `transitionrun`/`start`/`end` events
  report registered properties by name. See `examples/property.html`.
- **Text entry:** `<input>` (`value`, `placeholder`, `maxlength`, `type="password"`) is a one-line text field
  that up to eight users edit apart, even the same field at once: each has their own caret and selection, in
  their own color, and one user's typing shifts the others' carets rather than moving them. Arrow keys, Home,
  End, Backspace, Delete and select-all edit; a click puts the caret by the point; the field scrolls to keep the
  caret in view; Ctrl or Alt with the arrows moves by word, a double click selects one, and copy, cut and paste
  go through the host's clipboard. Typed text and an input method's composition come from the host
  (`Input::Text`, `Input::Compose`), the composition shown underlined in the field until it's committed;
  `Document::text_input` says where the field and its caret are, and which keyboard it wants, for a system
  keyboard or prompt to open with. Or set a user's keyboard to
  `KeyboardMode::OnScreen` and Enter or a click on a field opens Sprig's on-screen keyboard for that user alone,
  driven by their d-pad, with shift and a symbols page: what a console's own keyboard would pause everyone for.
  `inputmode`, `enterkeyhint`, `autocapitalize` and `autocorrect` choose its keys, its Enter key and its Shift
  ([keyboards a field asks for](#keyboards-a-field-asks-for)).
  Carets, selections and keys are elements (`sprig-caret`, `sprig-selection`, `sprig-key`), so a page restyles
  them with CSS, and a caret moving repaints only itself. `examples/players.html` is a character select with a
  name field per player. A `<textarea>` is the same over several lines: its text wraps, Enter types a line break,
  Up and Down move a line, Home and End go to the line's ends, it scrolls to keep the caret in view, and a
  selection over lines is drawn on each. Its text in markup is its starting value.
- **Checkboxes, radio buttons and sliders:** `<input type="checkbox">`, `type="radio"` and `type="range"`
  (`checked`, `name`, `min`, `max`, `step`, `value`). A click, Space or a gamepad's press toggles a checkbox and
  checks a radio button, which unchecks the rest of its group (one `name` in one `form`), and the arrow keys move
  the check through a group. A `<label>` activates the control it names with `for`, or holds. A slider follows
  the pointer pressed or dragged on it (a touch moving along it, not across), its arrow keys move it by its
  `step`, Page Up and Down by a tenth, Home and End to its ends. Each change is `KeyOutcome::Edited`;
  `Document::checked`, `set_checked`, `value`, `set_value` and `range` read and set them, from C too. `:checked`
  matches, and the marks are elements (`sprig-check`, `sprig-track`, `sprig-fill`, `sprig-thumb`) a page
  restyles.
- **Drop-down lists:** `<select>` with `<option>`s (`value`, `label`, `selected`, `disabled`) and `<optgroup>`s.
  A click, Space or Enter opens its list (`:open`) under it, or over it when there's no room below, above
  everything and outside its scroll containers' clips; a click on an option, or Enter, chooses it, and Escape,
  Tab or a press elsewhere closes the list. Closed, the arrow keys, Home and End choose. Options added, removed
  or relabeled are taken in. Typing searches display labels, repeated letters cycle, and rapid text extends
  the prefix; each user has a separate one-second search. Open pickers highlight matches until committed.
  Each choice is `KeyOutcome::Edited`; `value`, `set_value`, `selected_option`,
  `select_option` and `is_open` read and set it, from C too. The chosen option matches `:checked`, and the box,
  arrow and list are elements (`sprig-shown`, `sprig-arrow`, `sprig-picker`, `sprig-option`, `sprig-group`) a
  page restyles. A `multiple` select, or one with a `size` over 1, is a list box: its options always shown,
  `size` rows of them (4 by default) in a `sprig-list` that scrolls. A click chooses one; in a `multiple` one,
  Ctrl and Shift clicks add, let go and choose a run, Shift and Ctrl with the arrow keys do the same, Space adds
  or lets go and Ctrl+A chooses all. `selected_options`, `option_selected` and `set_option_selected` read and
  set them, from C too. Mouse/pen range drags support Shift, Ctrl/Command and edge autoscroll, with per-user
  anchors and cancellation. [List selection](input.md#selecting-list-box-ranges) describes the input policy.
- **Input:** `Document::input(user, Input)` takes every host's input and answers with what it did and what it
  left (taken or not, what was activated or edited, what scrolled past the page, a pinch). Mouse, touch (taps, adjusted onto
  small targets beside them, drags that scroll and fling, two-finger pans and pinches, `touch-action`), pens (pressure, tilt, twist, the eraser), the
  wheel and touchpad gestures, keys named as the web names them, on any layout, input methods, the clipboard,
  gamepads (d-pad and stick navigation with repeat, the right stick scrolling) and selecting text on the page where
  `user-select` allows, for up to eight users at once.
- **Drag and drop:** `draggable="true"` elements dragged onto `dropzone` targets (with `drop-action="move"` the
  target takes them in, where they were let go: boards and lists to reorder, with no code), and the system's drags (files
  from the desktop, text, links) dropped on the same targets, with `:dragging`, `:drop` and `:drop(active)` to
  style them. `Document::drag` lets an app inspect what's being dragged, a file's name, type and path, before it
  lands. The window and the playground pass the system's drags in; `examples/drag.html` shows it.
  See [`docs/input.md`](input.md).
- **Vector drawing:** inline `<svg>` with `path` (all of SVG's path data, arcs included), `rect`, `circle`,
  `ellipse`, `line`, `polyline`, `polygon` and `g`; `viewBox` and `preserveAspectRatio`; fills (nonzero and
  even-odd), strokes with every join and cap and dashes, `linearGradient` and `radialGradient` (focal points,
  spread methods, `gradientTransform`, `href` chains) through `fill="url(#id)"`, `transform`, opacities and
  `currentColor`; `clipPath`, `symbol` and `use`, nested `svg` viewports, and group opacity; `fill`,
  `stroke` and the rest are CSS properties too, so `.icon:hover path { stroke: red }` works. Shapes zoomed in
  or in perspective are covered exactly per pixel from their edges, sharp at any zoom, with no atlas memory;
  drawn as they are, moved, turned or shrunk, they come from masks in the atlas, which are as sharp and draw
  faster. A translucent stroke that crosses itself isn't darker there. The CPU and GPU draw the same pixels.
- **Clip paths:** `clip-path` on boxes and svg elements, with `inset()`, `circle()`, `ellipse()`, `polygon()`,
  `path()` and `url(#id)` of an svg `clipPath`, rotated with whatever they clip. They're evaluated exactly per
  pixel, sharp at any zoom, with no atlas memory (a clip of more than 8 parts is drawn as a mask, and so is a
  `path()` or svg `clipPath` that isn't zoomed in, which is as sharp). See
  `examples/achievements.html`, whose badges morph between shapes.
- **Masks:** `mask` or `mask-image` on boxes, with a gradient (its alpha) or `url(#id)` of an svg `mask`, and
  `mask="url(#id)"` on svg elements: by luminance or alpha (`mask-type`), in a region (`maskUnits`, `x`, `y`,
  `width`, `height`), with `maskContentUnits`. What a mask draws, and what it masks, repaint in place.
- **Svg text:** `text` and `tspan` at `x`, `y`, `dx` and `dy`, in the page's fonts (`font-family`, `font-size` in
  user units, `font-weight`, `font-style`), placed by `text-anchor` and `dominant-baseline`, and painted like a
  shape: filled with a color it's glyph runs, as crisp as the page's text; in a gradient, stroked, or turned, it
  draws its glyphs' outlines. Clip paths, masks and `use` work on it, and changing its text repaints in place.
- **Lottie:** `<lottie src="spinner.json" loop>` plays a Lottie (Bodymovin) animation, fitted into its box: shape
  layers (paths, rectangles, ellipses, stars and polygons with rounded points, groups), fills, strokes with dashes,
  linear and radial gradients, trim paths, repeaters, round corners, offset paths, pucker and bloat, zig-zags,
  merge paths (filled; strokes follow each shape's outline), solids, image layers (embedded, or files beside the animation, loaded as the page's images are), precomps with
  time remapping (clipped to their size), parenting, auto-orient, slots, layer masks (every mode, inverted, animated, expanded, feathered, with opacity), track mattes
  (alpha and luma, inverted or not), the blur, drop shadow, fill, tint, tritone and stroke effects, text layers (in the
  glyphs the file carries, or else in the page's fonts by family and style, shaped and kerned; aligned, tracked, wrapped in their box,
  stroked; text animators moving, turning, scaling, fading, recoloring and tracking the glyphs their range selectors pick), every transform property, Bézier easing, holds and motion paths, and the `loopOut`, `loopIn`, `wiggle`
  and `time` expressions. It draws through the same vector paths as svg, between the page's own boxes and text, and
  each clock tick repaints just its commands. Each element plays on its own: `pause_lottie`, `play_lottie`,
  `seek_lottie`, `set_lottie_speed`, `play_lottie_segment` and `play_lottie_marker` (by the file's markers) on the
  `Document`, `sprig_document_lottie_*` from C. Files are read to the
  [Lottie Animation Format 1.0.1](https://lottie.github.io/lottie-spec/1.0.1/) specification, its defaults included
  (round caps and joins, intersecting masks), with After Effects' extensions besides (text, effects, expressions,
  the shape modifiers the spec leaves out). `sprig check` names what a file uses that isn't drawn: a key that's in
  neither, a value the spec doesn't define, a feature not drawn, or a file made for a newer spec version.
- **Images:** `<img src="logo.png">` draws a PNG, JPEG, GIF, WebP, QOI, BMP, TGA, DDS or KTX2 file (block-compressed BC1–BC5
  and BC7 included, decoded on load; a camera's EXIF orientation turned upright, as browsers show it; an
  animation's first frame, with an `animated-image` warning), sized by its `width` and `height` attributes, its CSS size or the image's own,
  keeping the image's shape when only one is given. `object-fit` (`fill`, `contain`, `cover`, `none`,
  `scale-down`), `object-position` (including `right 10px bottom 5px` edge offsets), `border-radius` and
  `image-rendering: pixelated` work; an image drawn smaller
  draws from a smaller mip level. An SVG file draws as shapes, not pixels, sharp at any size: its `width` and `height`, or
  its `viewBox` fitted in 300 by 150, give its own size (see [the SVG images example](../examples/vector-images.html)). `background-image: url(tile.png)` draws one as a background layer, with
  `background-size` (`auto` is the image's size), `-position` (one to four values) and `-repeat`. The same
  standard positions place radial/conic gradient centers and circle/ellipse clip centers. See
  [the positions example](../examples/positions.html). `Document::open` loads what a page
  names beside it, and a host gives its own with
  `Document::load_image(src, bytes)` or `set_image(src, image)`. The GPU keeps images in an atlas of their own,
  held to a budget (`RenderCore::set_image_atlas_budget`, 64 MiB to begin with), made only once a page draws one.
  For game art, `src="sheet.png#xywh=32,0,16,16"` (pixels or `percent:`) draws one region of a sprite sheet, which
  is loaded once and shares its atlas space with every other region of it. `image-tint: <color>` multiplies an
  image, a background image or a border image by a color (`currentColor` works). `border-image` and its longhands
  draw nine-slice frames from URL images or procedural gradients: the source is cut into corners, sides and a middle, and the sides and middle are
  stretched, repeated, rounded or spaced. Spacing keeps at most nine image commands even for large repeat
  counts, with equal gaps before, between and after whole tiles; a region too small for one tile stays empty.
  Engine textures can also be image sources: `Image::external` in Rust or `sprig_document_set_image_texture`
  in C associates an address with a host texture key. wgpu and Lumina sample it directly, including render
  targets updated each frame, with optional CPU reference pixels. See [the engine contract](engines.md#engine-textures-as-images).
  Lumina batches compatible adjacent engine/atlas images and unmasked layer composites, retaining immutable
  texture-selector tables across draws; unchanged tables upload no selector bytes.
  See [Bindless Advantage](design.md#bindless-advantage).
  An `img`, `svg`, `canvas` or `lottie` is a block unless styled `display: inline` (or `inline-block`), when it
  sits in its line of text like an inline block, its bottom edge on the baseline.
- **Text:** `-webkit-text-fill-color` sets and animates HTML text's foreground independently of `color`,
  without changing borders, decorations, shadows or SVG `fill`. `-webkit-text-stroke` and its `-width` and
  `-color` longhands add centered outlines, inherited by generated text, controls and ellipses. Stroke color
  transitions and keyframes run on GPU tracks; widths switch discretely in keyframes and `allow-discrete`
  transitions. The `font` shorthand, `font-family`, `font-size`, `font-weight`, `font-style`, `line-height`, `text-align`, `white-space`,
  `overflow-wrap` and `word-break` (a word too wide for its line overflows it unless told to break), `letter-spacing` (in svg text too), `text-transform` (`uppercase`, `lowercase`, `capitalize`, in svg text too), `font-variant-numeric` (tabular, lining or old-style figures, fractions, ordinals, slashed zeros: where the font has the OpenType feature), `vertical-align` (`sub`, `super`, `middle`,
  `text-top`, `text-bottom`, `top`, `bottom`, lengths and percentages, on text and inline boxes alike; `sub` and
  `sup` elements use it). Line heights can be smaller than the font, with ink extending past the line box.
  `white-space: pre-line` collapses spaces/tabs while keeping newlines, including across inline elements.
  `pre` counts trailing spaces; `break-spaces` also wraps between spaces and counts them for intrinsic sizing.
  Tab stops and conditional `pre-wrap` hanging remain incomplete; see the design.
  Inline elements' padding, borders and margins (room in the line before and after
  their text, sliced where lines break), and `text-decoration`
  (`underline`, `overline`, `line-through`, in any color) with its `-line`, `-color` and `-style` (`solid`, `double`, `dotted`, `dashed`, `wavy`)
  longhands, plus `text-decoration-thickness` (lengths, percentages, `auto`, `from-font` and draft width keywords).
  Originating thickness follows decorated descendants; see [text decoration behavior and limits](text-decorations.md).
  `text-shadow`, any number, offset and blurred, each
  static blurred glyph cached like any other. Animated shadows reuse unblurred glyph masks and retained blur
  passes; blur, offset and color advance on GPU tracks with only a clock upload. `text-overflow: ellipsis` ends a line that runs out of a clipping
  container in `…`, and `line-clamp` (or `-webkit-line-clamp`) keeps a block's first lines, the last ending in
  `…` when more were cut. `text-fit` (`grow` or `shrink`, `consistent`, `per-line` or `per-line-all`, with an
  optional limit) scales broken lines to fill their width: a title as large as its box, a translated label just
  small enough for its button. Sprig's own `text-fit: shrink box` wraps a paragraph again at the one size that
  fits both its box's width and height.
  Big text, and text scaled up by a transform, is drawn from each glyph's multi-channel distance field (from 48
  device pixels up): one field per glyph serves every size, so headings stay sharp at any zoom without a mask per
  size. Smaller text keeps hinted, cached coverage masks.
  Inter (variable weight, upright and italic) is built in, so a page renders the same on every machine.
  Turn on system fonts (`Document::set_system_fonts`, `--system-fonts` in the CLI) and Sprig finds families
  among the installed fonts as a browser does: by family name and weight, with italic faces and variable
  weight axes, `serif`, `monospace` and `system-ui` standing for the platform's own, and characters the chosen
  font lacks (CJK, Hangul, Devanagari, symbols) drawn from the platform's fallback fonts. Fonts the host adds
  come before installed ones of the same name.
- **Values:** every CSS length unit (`px`, `%`, `em`, `rem`, `ex`, `ch`, `lh`, `rlh`, `vw`, `vh`, `vmin`, `vmax` and
  their small, large and dynamic forms, the container units, `cm`, `mm`, `in`, `pt`, `pc`, `Q`), `calc()`, `min()`, `max()`
  and `clamp()` of them, percentages included, and custom properties with `var(--name, fallback)`. `@property`
  registers a custom property with a `syntax` (`'*'`, `<length>`, `<number>`, `<percentage>`,
  `<length-percentage>`, `<color>`, `<angle>`, `<time>`, `<integer>`, `<resolution>`, `<custom-ident>` and
  keywords, joined with `|` and repeated with `+` or `#`), whether it `inherits`, and an `initial-value`: an
  element that doesn't set it has the initial value, and its value is computed (lengths in pixels, colors as
  `rgb()`), so children inherit `2em` as the parent's pixels. A value that doesn't match the syntax is the
  inherited or initial value, with a warning; an invalid rule is dropped with an error. Hosts register them too
  (`Document::register_property`, as `CSS.registerProperty()`). `<image>`, `<url>`, `<string>` and
  `<transform-function>`/`<transform-list>` syntaxes aren't supported yet (an error says so). Every supported
  property accepts `inherit`, `initial`, `unset`, `revert` (origin rollback) and `revert-layer`, including shorthands. The `all` shorthand resets supported properties while preserving direction
  and custom properties.
  Style rules nest as CSS nesting writes them: `.card { color: red; &:hover { ... } .title { ... } > img { ... } }`,
  with `&` standing for the parent's selectors (as `:is()`, so with its specificity), a selector without `&` relative
  to the parent, and `@media`, `@container`, `@supports` and named `@layer` blocks inside a rule applying to it. Nesting is
  flattened when the sheet is read, so a nested sheet styles as fast as the flat one it stands for.
  `@layer` supports ordering statements, named and anonymous blocks, nested layers and cross-sheet merging.
  Later layers win normally; earlier layers win with `!important`. Inline styles win at either importance.
  Layer rollback also works with variables, generated content and keyframes.
  `@supports` tests declarations and `selector()` support, with nested `not`/`and`/`or` conditions.
  Inactive branches cannot introduce rules, layers or animations.
  `@container [name] (width > 400px)` styles an element by the size of the nearest container around it that
  can answer (by name, and by the axes its `container-type` sizes it in; an element's own box for its `::before`
  and `::after`): `width`, `height`, `inline-size`, `block-size`, `aspect-ratio` and `orientation`, with min/max,
  ranges and `not`/`and`/`or`, nested in each other and in style rules. Sizes are the containers' content boxes
  from layout: when one changes what a container answers, what's in it is styled and laid out again in the same
  frame. `style()` and `scroll-state()` queries aren't supported. Container units (`cqw`, `cqh`, `cqi`, `cqb`,
  `cqmin`, `cqmax`) are of the nearest container on their axis (an `inline-size` one gives widths only), and of
  the viewport where there's none; what uses them follows its container as it resizes.
  `@media` adapts to viewport width, height, aspect ratio and orientation, with min/max and range syntax.
  Query changes restyle the page, update layer order and animation lookup, and trigger transitions; resizes
  within the same query results reuse the rule index. `<style media>` and stylesheet `<link media>` use
  the same queries, including runtime attribute changes. Repeated links retain their conditions and order.
  `prefers-color-scheme` and `prefers-reduced-motion` read explicit host preferences through Rust or C;
  changes restyle the live page and survive reload. `pointer`, `hover`, `any-pointer` and `any-hover` read
  host capabilities, including mixed touch/mouse setups. `resolution` supports dppx/x, dpi, dpcm and ranges;
  C, window and web hosts supply their output scale automatically. Other media features remain unsupported.
  CSS escapes work in selectors, property and animation names, layer names, units, strings and URLs.
  Case-sensitive names keep their case; escaped punctuation stays part of its name.
  `!important` honors author, user and user-agent priority, including inline styles and custom properties.
  Hosts can supply user preferences with `Document::set_stylesheet_with_origin` or
  `sprig_document_set_stylesheet_origin`; important user rules override application styling.

- **Directional focus:** draft CSS UI `nav-up`, `nav-right`, `nav-down` and `nav-left` route arrows/d-pad
  input to an element ID, including ordinary elements outside the Tab order. Self-routes hold focus; invalid
  targets fall back to geometric navigation. Routes stay within one document. See [input](input.md#directional-focus-routes-draft-css-ui)
  for control precedence, live reload, discrete animation and the remaining syntax limits.

`sprig spec` lists all of it, with each planned feature's milestone.

## From Rust

Sprig is one crate, `sprig-ui`, used as `sprig`:

```toml
[dependencies]
sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig" } # the document and the CPU renderer
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["wgpu"] }   # and the GPU renderer, on wgpu
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["window"] } # and a live-reloading window
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["im"] }     # and immediate mode
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["bind"] }   # and data binding
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["components"] } # and the default components and theme
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["widgets"] }   # and retained widgets, with the ui! macro
# sprig-ui = { git = "https://github.com/Azazel-Labs/Sprig", features = ["reflector"] } # and the inspector
```

With no features it compiles no GPU or windowing code, for an engine that draws with a renderer of its own: it reads
the display list (a short list of drawing commands, patched in place, with the ranges each change touched), or each
frame's `FrameDelta` on its render thread.

Its default feature `threads` splits big batches of work in an update (thousands of texts changing at once)
across rayon's global pool. An engine with a job system of its own implements `sprig::Jobs` over it (one method:
run a batch and return when it's done) and gives it to the document with `doc.set_jobs(Pool::new(jobs))`;
`Pool::serial()` keeps an update on its thread. `default-features = false` leaves rayon out.
C hosts select the same scheduling choices with `sprig_jobs_new`, `sprig_jobs_serial` and
`sprig_document_set_jobs`; see [the worker-pool guide](jobs.md) and [the C example](../examples/c/jobs.c).
For a separate render thread, C hosts record owned `SprigFrame` packets and apply them to a render-owned core;
[the frame-handoff guide](frames.md) covers ordered deltas, reusable packets and full-snapshot recovery.

The other default, `system-clipboard`, has the window (`window`) copy and paste through the system's clipboard with
arboard. Without it the window keeps a clipboard of its own, and either way `window::Options::clipboard` takes yours:
any `Clipboard`, wrapped in a `window::SharedClipboard`.

```rust
use sprig::{Document, Viewport};

let mut doc = Document::open("examples/dashboard.html")?;
for d in doc.diagnostics() {
    eprintln!("{}: {}", d.code, d.message);
}
let frame = doc.frame(Viewport { width: 1000.0, height: 800.0, auto_height: true });
let image = doc.render(&frame, 2.0); // RGBA8, 2 device pixels per CSS pixel

// Live update: replace a style sheet, then take a new frame.
doc.set_stylesheet("theme.css", "body { background: #fff }");
```

A live document keeps its frame and updates it in place. Change it (`set_class`, `set_attr`, `set_text`,
`set_hovered`, `set_state`), then call `update`, which redoes only what the changes reach and says what changed
in the display list:

```rust
let card = doc.element_by_id("card").unwrap();
doc.set_class(card, "selected", true);
let damage = doc.update(viewport); // Damage::None, Damage::Paint(command ranges), Damage::Splice or Damage::Full
let frame = doc.current().unwrap(); // the live frame

if let Some(n) = doc.scroller_at(x, y, (0.0, wheel_dy)) { doc.scroll_by(n, (0.0, wheel_dy)); } // or scroll_to
let damage = doc.update(viewport); // Damage::Paint: the scroll container's one transform
```

For repeated class changes, `doc.class("selected")` registers a document-scoped `ClassId`;
`set_class_id` and `has_class_id` use it directly. The C API exposes the same operations through `SprigClass`.
See [registered classes](classes.md) for lifetime rules and examples.

Elements are added, moved and removed between updates too. Each edit checks its nodes and says why it was
refused (`EditError`); a removed element lets go of the hover, press and focus it held:

```rust
let list = doc.element_by_id("list").unwrap();
let rows = doc.insert_html(list, None, r#"<div class="row"><span>New</span></div>"#)?; // None: at the end
let copy = doc.insert_clone(list, doc.tree().node(list).first_child(), rows[0])?;   // a copy, at the start
doc.move_node(rows[0], list, Some(copy))?;
doc.remove(copy)?;
let damage = doc.update(viewport);
```

A box that holds several children (a card, a row) is drawn in its own coordinates, through a translation, so a
resize that moves cards, or a row that pushes the rows under it down, rewrites one transform per box that moved
and leaves what's inside. `DisplayList::flattened` gives the list in page coordinates, for reading where things
are.

A list too long to keep a row for every item is a `VirtualList`. Write one row in a scroll container, as the
template; the list makes as many rows as fit in view, and one more, and moves a row from one end to the other as
it scrolls, binding it to the item that came into view. Rows are as tall as the template. Items inserted or
removed (`VirtualList::insert`, `VirtualList::remove`) keep the rows that show them, moved: a feed that takes a
new item at the top binds one row.

```rust
// <div id="log" style="height: 400px; overflow-y: scroll"><div class="row"><b>time</b> <span>message</span></div></div>
let log = doc.element_by_id("log").unwrap();
let mut list = sprig::VirtualList::new(&mut doc, log, entries.len())?; // after a first update
// Each frame, before update: bind the rows that show a different item.
list.sync(&mut doc, |doc, row, i| {
    doc.set_text(row.texts[0], &entries[i].time);
    doc.set_text(row.texts[1], &entries[i].message);
});
let damage = doc.update(viewport);
let clicked = doc.hit_test(x, y).and_then(|n| list.item_at(&doc, n));
```

Markup inserted again and again (a row, a card, a widget) is parsed once as a `Template` and copied in after:

```rust
let row = doc.template(r#"<div class="row"><b>_</b> <span>_</span></div>"#)?; // one element, kept out of the page
let copy = doc.insert_template(list, None, &row)?;                             // as cheap as insert_clone
```

`Document::input` answers each input with what it did; a caller that reads input once a frame instead turns the
event log on and reads the frame's events: presses, drags and releases with the element under them, and the
buttons activated, fields edited and submitted, and focus moved, for every user. Nothing takes them, so the
immediate-mode layer, the widgets and the app's own code on one page each read them all; each update starts the
next frame's. A reader that runs more than once a frame keeps an `EventCursor` and reads each event once.

```rust
doc.set_event_log(true);
// ... doc.input(user, input) as input comes in ...
for e in doc.events() {} // Event { user, node, kind: EventKind::Activated | Press { x, y } | Drag { .. } | .. }
let mut cursor = EventCursor::default();
let new = cursor.read(&doc); // what's come in since this cursor last read
doc.update(viewport);
```

The same log reports the page's keyframe animations as each update reaches them: their start, iterations, end and
cancel, as `animationstart`, `animationiteration`, `animationend` and `animationcancel` do.

```rust
doc.animation_events(); // the last update's: AnimationEvent { node, name, kind: Start | Iteration | End | Cancel, elapsed }
doc.transition_events(); // TransitionEvent { node, pseudo, property, kind: Run | Start | End | Cancel, elapsed }
```

Transition notifications include delays, cancellation and interrupted reversals, and also appear in the
optional inspector history. Rust and C readers share the same state; see [contracts and differences](transition-events.md).

### Keyboards a field asks for

A text field says which keyboard it wants with the attributes browsers read, and `doc.input_hints(user)` (the
field a user is typing into) or `doc.input_hints_of(field)` gives them as a `TextInputHints`:

| Field | `TextInputHints` |
|---|---|
| `inputmode`: `none`, `text`, `decimal`, `numeric`, `tel`, `search`, `email`, `url`; without it, `type` (`email`, `url`, `tel`, `search`, `number`) | `mode: InputMode` (`type="number"` is `InputMode::Number`: digits with a sign and a decimal point) |
| `enterkeyhint`: `enter`, `done`, `go`, `next`, `previous`, `search`, `send` | `enter: EnterKey` (`Default` when it's left out) |
| `autocapitalize`: `none` (or `off`), `sentences` (or `on`), `words`, `characters`; the field's, else its form's (not for an email, url or password input) | `capitalize: Capitalize` (`Default` when neither says) |
| `autocorrect` (`on`/`off`; the field's, else its form's), else `spellcheck` (`true`/`false`) on the field or around it | `autocorrect: bool`: on for text and search fields, off for passwords and the rest |
| `<textarea>` | `multiline: true` |
| `type="password"` | `secret: true` |

A value Sprig doesn't know is a warning in the page's problems, from markup or from `set_attr` (`inputmode="number"`
says to use `type="number"`), and so is a hint on an element nothing reads it from; the field then takes its
keyboard from its `type`. Without markup, `doc.set_input_hints(field, hints)` writes the attributes;
`Ui::input_hints(hints)` before a `text_field` or `search` does it in `sprig-im` and `sprig-widgets`, and C has
`sprig_document_input_hints`, `sprig_document_input_hints_of`, `sprig_document_set_input_hints` and
`sprig_ui_input_hints`.

**Sprig's on-screen keyboard** lays itself out for the mode, and its `sprig-keyboard` carries `data-mode` (the
mode's name) for CSS:

| Mode | Keys |
|---|---|
| `text`, `search` | letters, Shift, the symbols page, `,` Space `.` Enter |
| `email` | letters, with `@` and `.` beside a narrower Space |
| `url` | letters, with `/`, `.com` and `.` in place of Space |
| `numeric` | a 0–9 pad, Enter and Backspace |
| `decimal` | the pad with a decimal point (always `.`) |
| `number` | the decimal pad with `-` |
| `tel` | a phone pad: digits, `*`, `#`, `+` |
| `none` | no keyboard opens; Enter on the field acts as on a real keyboard |

Keys are `sprig-key` elements with `data-key` (`a`, `1`, `shift`, `symbols`, `space`, `backspace`, `enter`,
`.com`...); Shift is `.on` once and `.locked` for `characters`. The Enter key's `data-enter` and label follow
`enterkeyhint`: Done by default (Search in a search field), Enter, Go, Next, Prev, Search or Send. Next and
Previous move the focus as Tab and Shift+Tab do, and the keyboard opens again by the next field; Go, Search, Send
and Enter submit (Enter types a line break in a textarea); Done closes the keyboard. Next and Previous move the
focus on a real keyboard's Enter too. `autocapitalize` turns Shift on by itself at a word's start (`words`), a
sentence's (`sentences`) or always (`characters`); without it Shift is the user's alone. Moving to a field that
wants another mode, or changing a hint while the keyboard is open, rebuilds only the rows that differ; the gamepad's
focus moves to the new first key when its key went.

**System keyboards.** Hosts pass the hints on to the platform's own keyboard. The bundled window gives winit's
`ImePurpose` (`Password` for a secret field, `Terminal` without autocorrect, else `Normal`; only Wayland reads it
today); the web playground sets them on its hidden text box. On other platforms:

| `InputMode` | iOS `UIKeyboardType` | Android `inputType` | Xbox `InputScope` | Steam `EGamepadTextInputLineMode` / `EFloatingGamepadTextInputMode` |
|---|---|---|---|---|
| `Text` | `.default` | `TYPE_CLASS_TEXT` | `Default` | `SingleLine` (`MultipleLines` when multiline) / `SingleLine` |
| `Search` | `.webSearch` | `TYPE_CLASS_TEXT` + `IME_ACTION_SEARCH` | `Search` | `SingleLine` / `SingleLine` |
| `Email` | `.emailAddress` | `TYPE_TEXT_VARIATION_EMAIL_ADDRESS` | `EmailSmtpAddress` | `SingleLine` / `Email` |
| `Url` | `.URL` | `TYPE_TEXT_VARIATION_URI` | `Url` | `SingleLine` / `SingleLine` |
| `Numeric` | `.numberPad` | `TYPE_CLASS_NUMBER` | `Digits` | `SingleLine` / `Numeric` |
| `Decimal` | `.decimalPad` | `TYPE_CLASS_NUMBER` + `TYPE_NUMBER_FLAG_DECIMAL` | `Number` | `SingleLine` / `Numeric` |
| `Number` | `.numbersAndPunctuation` | `TYPE_CLASS_NUMBER` + `FLAG_DECIMAL` + `FLAG_SIGNED` | `Number` | `SingleLine` / `Numeric` |
| `Tel` | `.phonePad` | `TYPE_CLASS_PHONE` | `TelephoneNumber` | `SingleLine` / `Numeric` |
| `None` | no keyboard (an empty `inputView`) | don't show the soft input | no keyboard | no keyboard |

`secret` is iOS's `isSecureTextEntry`, Android's `TYPE_TEXT_VARIATION_PASSWORD` (`TYPE_NUMBER_VARIATION_PASSWORD`
on a pad), Xbox's `Password` scope and Steam's `k_EGamepadTextInputModePassword`. `enter` is iOS's
`UIReturnKeyType` (`.done`, `.go`, `.next`, `.search`, `.send`, `.default` for Enter), Android's `IME_ACTION_*`
(`DONE`, `GO`, `NEXT`, `PREVIOUS`, `SEARCH`, `SEND`, `NONE` for Enter); Xbox and Steam keyboards don't label it.
`capitalize` is iOS's `autocapitalizationType` and Android's `TYPE_TEXT_FLAG_CAP_*`; `autocorrect` is iOS's
`autocorrectionType` and Android's `TYPE_TEXT_FLAG_AUTO_CORRECT` (or `TYPE_TEXT_FLAG_NO_SUGGESTIONS` when off).
`examples/input.html`'s Keyboards card has a field of each.

### Showing web pages (experimental)

**Experimental:** the browser is behind the `browser` feature (`web` turns it on too), and what it shows and its
API may change in any release; from C, build sprig-capi with `--features browser` and define
`SPRIG_FEATURE_BROWSER` before including sprig.h.

`sprig::components::browser::Browser` shows pages written for browsers: it reads a page and the style sheets and
images it links to through a `Fetch` the host gives it (`Files` reads this machine's files; `Web`, with feature
`web`, reads `http:` and `https:` pages too, following redirects), follows the links that are clicked, and keeps a history to go back and forward
through. What Sprig can't show it leaves out and goes on drawing, and `Browser::diagnostics` lists every such
thing for the developer. It runs no scripts: a page shows what its markup and style sheets say, as a browser
with scripts turned off shows it, and a host with an engine of its own plugs it in with `Browser::set_scripting`.

```rust
use sprig::components::browser::{Browser, Navigation};

let mut browser = Browser::files();
browser.navigate("file:///D:/site/index.html")?;
// Each frame: give browser.document_mut() its input, then
if let Some(Navigation::External(url)) = browser.poll() { /* a mailto: link, say: the host's to open */ }
browser.document_mut().update(viewport);
```

A host with an HTTP stack of its own (an engine's, an async runtime's) makes the browser with `Browser::queued()`
instead: it hands out each page, style sheet, image and script it needs as a `Request`, and the host answers
whenever it has the bytes, from any thread, through a `Responder`. A new page is shown once its style sheets are
in; images appear as they arrive, and answers for a page that was left are dropped.

```rust
let mut browser = Browser::queued();
browser.navigate("https://example.com/")?; // Navigation::Requested until it's in
while let Some(request) = browser.next_request() {
    let answers = browser.responder(); // a handle: send it to callbacks or other threads
    my_http.get(&request.url, move |result| answers.respond(request.id, result.map(Response::new)));
}
// Each frame, poll() takes the answers that came in and shows what they make.
```

From C, C++ or an engine's plugin it works the same way: `sprig_browser_new`, `sprig_browser_next_request`, then
`sprig_browser_respond` (or `sprig_responder_respond` from any thread), and `sprig_browser_poll` each frame.
`sprig_browser_document` is the page, a `SprigDocument` that updates and draws as any does and keeps its pointer
whichever page is shown. Fonts given with `sprig_browser_add_font` (`Browser::add_font`) are every page's, and the
host's media and job settings carry from page to page.

The page is a `Document` of its own, so its style sheets can't restyle the host's UI. Draw it in a `canvas` of
the host's page (`browser::BROWSER`) with `Renderer::render_with`. Tables, frames and video get stand-ins of
about the right size until Sprig lays them out or plays them.

### Immediate mode

<img alt="Two windows drawn by sprig-im: Performance, with a frame-time plot, a progress bar and an inventory list in a collapsing section, and Settings, with a text field, a checkbox, a slider, radio buttons in a grid and two buttons" src="readme/im.png" width="100%">

With the `im` feature, `sprig::im` builds a page from Rust code every frame, as Dear ImGui does: no widget tree
to keep in step, and the widgets are styled elements. A frame that builds the same UI changes nothing (the update
is `Damage::None`), a label that changes is a text edit, a slider moving or a window dragged is repainted without
layout, and widgets that come and go are spliced in from templates.

No markup is needed: `Context::new` makes the UI the whole page, in an empty document (`Context::mount` puts it
in an element of a page of your own instead).

```rust
let mut doc = sprig::Document::new();
let mut im = sprig::im::Context::new(&mut doc);
// Each frame, after passing input to doc.input:
im.frame(&mut doc, |ui| {
    ui.window("Settings", |ui| {
        ui.text(format_args!("{fps} fps")); // no allocation
        if ui.button("Reset").clicked() { volume = 0.5; }
        ui.checkbox("Vsync", &mut vsync);
        ui.slider("Volume", &mut volume, 0.0..=1.0);
        for item in &inventory {
            ui.scope(item.id, |ui| ui.row(|ui| { ui.text(&item.name); ui.button("Drop"); }));
        }
        ui.collapsing("Advanced", |ui| ui.input_text("Name", &mut name));
    });
});
let damage = doc.update(viewport);
```

Widgets are matched to last frame's by id, from their label (`"Save##2"` shows "Save"), or by count for text and
the others without one; `ui.scope(key, ..)` keys a list's rows by item. Two widgets with one id are reported, with
the line that built the second (`im.problems()`). Every widget is one of Sprig's components (`sprig::components`,
feature `components`), a plain element with an `sp-` class, and their default theme is plain CSS: restyle it from
the page (`#ui .sp-button { .. }`, `--sp-accent`), or put classes of your own on the next widget with
`ui.class("danger")`. Markup written by hand with the same classes (`<button class="sp-button">`) looks the same,
and `components::Kit` puts copies of any component into a page and finds its parts.

For editors and tools, `sprig::im` also has drag fields (`drag`, `drag_int`, and `vec2`/`vec3`/`vec4` with colored
axes; drag to scrub, click to type), [numeric spin boxes](spin.md) (`spin`, shared with retained widgets
and C's `sprig_ui_spin`), toggles, searchable pickers (`combo`, `combo_enum`), a menu bar with menus,
submenus and check items, context menus, tabs, splitters (`split_h`, `split_v` with `pane`), docking (`dock`:
panels in stacks of tabs, a tab dragged onto another stack's middle to join it, an edge to split it, or between
tabs to go there, or let go over its own panel to float it in a window moved by its bar and sized by its corner; the layout a `DockLayout` the app keeps and saves as a line of text, and C's `sprig_ui_dock` keeps that line in a `SprigString`), panels, a toolbar with icon buttons, a status bar, tooltips, tree views that follow the arrow keys, logs that build only the lines in view,
property grids (`props`, `prop`, `prop_group`, and `inspect` for any value that implements `Inspect`), color pickers
(`color`, `color3`: a square of saturation and value, hue and opacity strips, the channels and the hex code), list
boxes with one or many chosen (`list_box`, `list_box_multi`), and tables whose headings sort and size their columns
and which build only the rows in view (`table`). The retained widgets (`sprig::widgets`) have the same controls (`dock` takes the layout as a `Var<DockLayout>`, builds each panel's content once and moves it with its panel), their
tables on `VirtualList`. Multiline text uses `ui.input_text_multiline("Notes", &mut notes)` in immediate mode
or `ui.textarea(doc, parent, "Notes", &notes)` with a retained `Var<String>` (also `textarea("Notes", notes)` in
`ui!`). C has `sprig_ui_input_text_multiline`; markup uses `<textarea>`. These share the core's editing,
selection and IME behavior, with Enter inserting a line break. Size them with `.sp-textarea` CSS.
Menus in both Rust front ends and the C immediate API support arrows, Home/End, Enter, nested Escape and
Tab exit and per-user Unicode label type-ahead. Context Menu and Shift+F10 open context menus from focus. [Menu input](menus.md) describes the controls and remaining gaps.
`components::set_flavor` restyles every control at once: `Editor` (dark and dense),
`EditorLight`, `App` (light and roomy), `AppDark`, `Hud` (for game overlays) and `Base`. `sprig view editor.rs` opens
an editor built this way, `sprig view gallery.rs` shows every control, and `sprig view table.rs` a table of
100,000 rows.

Data binding (feature `bind`) keeps any page's text, classes and attributes in step with values in Rust, markup
written by hand included. A binding runs again only when a value it read changes, and a frame where nothing was
written runs nothing:

```rust
use sprig::bind::{Bindings, bind};

let mut binds = Bindings::new();
let score = binds.var(0u32);
let health = binds.var(100u8);
binds.text(&mut doc, score_el, bind!(score => score.get()));
binds.class(&mut doc, health_el, "low", bind!(health => health.get() < 20));

score.set(250);       // whenever the game likes
binds.flush(&mut doc); // once a frame, before update: only the score's text changes
```

`binds.attr` and `binds.value` bind attributes and fields, `binds.input` binds a text field both ways, and
`binds.effect` runs any code of yours when what it read changes.

Markup can say what it binds itself: a `Model` names values, lists and a translator, and `Model::bind` reads
`{{expr}}` in text and `data-if`, `data-class-NAME`, `data-attr-NAME`, `data-value`, `data-checked`, `data-t` and
`data-for` on elements:

```html
<p>{{name}}: {{score}} points</p>
<li data-for="task, i in tasks" data-class-done="task.done">{{i + 1}}. {{task.title}}</li>
<input data-value=name>                       <!-- both ways -->
<h1 data-t=title>Settings</h1>                <!-- translated -->
<p>{{t('greeting', name: name)}}</p>                <!-- host formats named arguments -->
```

```rust
use sprig::bind::{Bindings, Model};

let model = Model::new(&binds);
model.value("name", &name).value("score", &score).list("tasks", &tasks);
model.translate(move |request| format_message(request)); // host returns Some(text), or None for a missing message
let bound = model.bind(&mut binds, &mut doc, doc.tree().root()); // bound.errors: what didn't parse or isn't named
model.locale_changed(); // when the language changes: translated text runs again
```

Translations receive typed named arguments and optional message attributes (`t_attr`). Empty results remain empty,
and formatted text is never interpolated again. C hosts use `SprigModel` and `SprigTranslate` for the same reactive
markup. For Fluent integration and the remaining internationalization gaps, see
[localization](localization.md).

Retained widgets (feature `widgets`) build the tree once and keep it in step with values: text, state and
structure follow `Var`s through data binding, events bubble up the tree until a handler handles them, and the
`ui!` macro writes it as markup-like Rust, with mistakes (an unknown widget, the wrong arguments, children for an
`<input>`) caught at compile time:

```rust
use sprig::widgets::{Ui, ui};

let mut doc = sprig::Document::new();
let mut ui = Ui::new(&mut doc); // the whole page; or Ui::mount on an element of your own
let app = ui.root();
let (volume, muted, players) = (ui.var(0.5), ui.var(false), ui.var(vec![]));
ui! { &mut ui, &mut doc, app; [volume, muted, players]
    window("Settings") {
        slider("Volume", volume, 0.0..=1.0)
        checkbox("Muted", muted)
        if !muted.get() { p.hint { "Sound is on" } }
        for p in players by p.id {           // keyed: reordered rows move, keeping their state
            text("{} ({} pts)", p.get().name, p.get().score)
        }
        button("Reset") => volume.set(0.5)
    }
}
ui.update(&mut doc); // once a frame, before update: handles input, then changes only what follows a write
```

An app's own styles can live in Rust too: `sprig::css!` (with `im`, `widgets` or `components`) is a sheet
written as CSS, with Rust comments, checked as it compiles. A property Sprig doesn't know, a value it can't read
or a selector it refuses is a compile error on the token it starts at, with the fix when Sprig knows one:

```rust
doc.set_stylesheet("app.css", sprig::css! {
    // The theme's widgets take their accent from this.
    body.sp-root { --sp-accent: #ff8a3d }
    .quest { display: flex; gap: 10px; padding: 0.5 em }  // `0.5 em`: Rust can't read `0.5em`
    .quest:hover { background: rgba(255, 255, 255, 0.08); transition: background-color 0.3s }
});
```

The inspector (feature `reflector`) reads a page: `outline` its elements, `details` one element's original markup
location, box, attributes and computed style, `problems` its diagnostics. `Reflector` shows them in a panel built with the
widgets in a separate document; they never enter the inspected page's tree:

```rust
let mut reflector = sprig::reflector::Reflector::mount(&mut panel, panel_root)?;
reflector.observe_events(&mut page);    // optional bounded history, independent of the application log
reflector.update(&mut panel);           // the panel's input
reflector.inspect(&page);               // after the page's update: its outline, the picked element, its problems
if reflector.picking() && moved { reflector.hover(&page, x, y); } // the pick follows the pointer
if reflector.picking() && clicked { reflector.pick(&page, x, y); } // a click keeps it
if let Some(rect) = reflector.highlight(&page) { /* outline it over the page */ }
```

Effects (`sprig::fx`) are vector shapes drawn by the thousand: lines, polylines with round joins and widths
that taper, discs, rings, arcs, pies and rounded rectangles, each one GPU instance whose shader works out its
coverage, with dashes, gradients, glow, additive light and lines thinner than a pixel that fade instead of
breaking up. An app registers an effect under a name, and a page names it in CSS: `effect: <name>` draws it
around the element every frame, at the document's time, on the CPU and the GPU alike. Its inputs are custom
properties, `--<name>-<input>`, so they cascade, a class, `:hover` or an inline style changes them live, and
they transition, typed by the effect's params (numbers and lengths ease, colors mix):

```rust
doc.register_effect("lightning", sprig::fx::lightning::Lightning::default()); // or your own `impl Effect`
```

```css
.card { effect: lightning; --lightning-color: #7fb4ff; --lightning-reach: 14px }
.card:hover { --lightning-strikes: 4; --lightning-reach: 22px }
.card { transition: --lightning-reach 0.6s ease-out } /* or `all` */
```

`examples/effects.html` (in the playground, with each effect's Rust in a tab) shows several, among them
[`orbit.rs`](../examples/rust/orbit.rs) and [`sparkle.rs`](../examples/rust/sparkle.rs), each under a hundred lines.
An effect is a stateless function of the element's box,
the time, a seed of its own and its inputs, so every renderer draws the same frame. Or build shapes yourself each
frame, as a game builds its particles, and draw them into a `canvas` of the page (or anywhere in your own pass):

```rust
let mut fx = sprig::fx::Fx::new();
fx.polyline(&points, false, &Stroke::new(3.0, color).glow(8.0, 0.8).add());
sprig::fx::lightning::crackle(&mut fx, &button_shape, time, seed, &Crackle::default());
effects.prepare(&device, &queue, &fx, draw.target_size, Placement { offset: [-draw.origin.0, -draw.origin.1], scale: 1.0 });
effects.draw_into(encoder, draw.target, Some(draw.scissor)); // in the canvas's capture_with / render_with callback
```

`sprig_fx::cpu::render` draws the same shapes on the CPU, the reference the GPU's are tested against; `cargo run
-p sprig-fx --features wgpu --example lightning` writes a few frames of lightning around a button.

On the GPU, with your own wgpu device and a non-sRGB target:

```rust
let mut renderer = sprig::gpu::Renderer::new(&device, wgpu::TextureFormat::Bgra8Unorm);
renderer.prepare(&device, &queue, &frame.display_list.scaled(2.0), doc.engine_mut()); // when the page changed
list.patch_scaled(&frame.display_list, &ranges, 2.0); // after Damage::Paint: only those commands, scaled
renderer.patch(&device, &queue, &list, &ranges, engine); // then only their instances
list.splice_scaled(&frame.display_list, &edit, 2.0); // after Damage::Splice (a list scrolled into another chunk)
renderer.splice(&device, &queue, &list, &edit, engine); // only the rows that came are drawn and uploaded
renderer.set_view((width, height), (0.0, scroll_y)); // a resize or scroll: one small write; the same view, none
renderer.render(&mut encoder, &target_view); // every frame you present; it records the uploads first
```

A `<canvas>` is where your engine draws: a game view, a forward-rendered model, video. Sprig draws what's under
it, calls you to record your own passes (your pipelines, your depth buffer) into its box, then draws what's over
it, such as a HUD:

```rust
renderer.render_with(&mut encoder, &target_view, |draw, encoder| {
    // draw.node is the canvas; draw.target, draw.rect (viewport) and draw.scissor say where to draw.
    let mut pass = encoder.begin_render_pass(/* draw.target, LoadOp::Load */);
    pass.set_viewport(draw.rect[0], draw.rect[1], draw.rect[2], draw.rect[3], 0.0, 1.0);
    pass.set_scissor_rect(draw.scissor[0], draw.scissor[1], draw.scissor[2], draw.scissor[3]);
    // ... your scene
});
```

A rectangular canvas is drawn straight into the target; a rounded one, or one inside a rounded clip or an
element's `opacity`, is drawn into a texture that Sprig composites with antialiased corners. See
[`engine_canvas.rs`](../crates/sprig-wgpu/examples/engine_canvas.rs), and the game HUD sample, whose world (sky,
stars, floor, the boss, embers) is one full-screen pass of the game's own shader in a canvas under the HUD
([`hud_world.rs`](../examples/rust/hud_world.rs), with the same pixels drawn on the CPU where there's no GPU). A
`sprig::window` draws the canvases given in `Options::canvases`.

The host chooses which thread owns the `Document` (parsing, input, style, layout and paint). It can share the game
thread, use a dedicated UI thread, or run as an exclusively scheduled task. Rendering can share its thread or
run separately. A dedicated UI owner keeps layout off the game thread; keeping the document on the game thread
includes layout in the game's frame budget. See the [threading models and SVG diagrams](design.md#threads),
including worker pools and the C API's current handoff restrictions. With a separate renderer, after each update the
document's thread records a `FrameDelta`: the commands that changed and the fonts the text engine gained, copied out.
The renderer's thread applies it to its `Mirror` (its own copy of the list and of the glyph outlines) and uploads
what changed, while the document goes on to the next frame. Both sides cost what changed, not the page's size, and
two deltas passed back and forth reuse their buffers:

```rust
// The document's thread:
let damage = doc.update(viewport);
let mut delta = spare.recv()?; // a delta the renderer is done with
doc.record_delta(&damage, scale, &mut delta);
frames.send(delta)?;

// The renderer's thread:
let delta = frames.recv()?;
mirror.apply(&delta);
if delta.is_full() || !renderer.patch(&device, &queue, &mirror.list, delta.ranges(), &mut mirror.glyphs) {
    renderer.prepare(&device, &queue, &mirror.list, &mut mirror.glyphs);
}
renderer.set_time(delta.time());
spare.send(delta)?;
```

`Document`, `DisplayList`, `Renderer` and the CPU renderer are all `Send`, and a renderer takes its glyph outlines
from anything that is a `GlyphSource`: the document's `TextEngine` on one thread, a `Glyphs` of its own on another.
`sprig::window` (behind `sprig view`) is this pipeline, working: the window's thread passes input to the page's
thread, which sends a delta each frame, empty when nothing changed. Deltas come back
only after a present, so the page records frames as fast as the display shows them and no faster.

An engine with a renderer of its own (a console's, Unreal's, a custom one on Vulkan or D3D12) draws Sprig with
`sprig::render`, the core under the wgpu renderer, with no GPU API attached. A `RenderCore` turns display lists
into draw data and patches it as they change; a backend owns nine buffers, an atlas texture, an image atlas texture
and a texture per layer, and after each call copies what the core lists, then replays its passes with one pipeline:

```rust
let mut core = sprig::render::RenderCore::new(max_texture_size);
core.set_atlas_budget(8 << 20); // glyph masks (and busy paths'): 16 MiB by default, least recently used pages go past it
core.prepare(&list, &mut glyphs); // or core.patch(&list, ranges, &mut glyphs)
for b in sprig::render::Buffer::ALL {
    my_gpu.ensure_buffer(b, core.capacity(b)); // a buffer that grows is written whole after
}
my_gpu.ensure_atlas(core.atlas_size()); // R8, square
for w in core.atlas_writes() { my_gpu.copy_to_atlas(w.x, w.y, w.width, w.height, w.pixels); }
if core.image_writes().next().is_some() { my_gpu.ensure_image_atlas(core.image_atlas_size()); } // RGBA8
for w in core.image_writes() { my_gpu.copy_to_image_atlas(w.x, w.y, w.width, w.height, w.pixels); }
for w in core.writes() { my_gpu.copy_to_buffer(w.buffer, w.offset, w.data); }
core.clear_writes();
for (i, pass) in core.passes().iter().enumerate().rev() {
    // Pass 0 is your target; each other pass draws into a texture of pass.size(), then is composited.
    my_gpu.replay(i, pass);
}
```

The shader is `sprig::render::SHADER`, in WGSL (naga or Tint translate it for other APIs), and the crate docs list
its bindings.

To see what a frame asks of the GPU without a GPU profiler, count it: `core.frame_stats()` (or
`renderer.core().frame_stats()` on wgpu) gives the render passes, draw calls and instances of what was prepared,
and the fragments each kind of instance shades, its quad as the vertex stage places it, clipped to its pass. It
also sums the fragment shader's loops (clip records tested, gradient stops read, blur taps) over the fragments
that run them, and prints as a table. `core.overdraw()` counts the fragments each pixel of the frame shades, in all
passes, and `heat_map()` colors them. `sprig render page.html --overdraw` writes that heat map instead of the page
and prints the counts:

```
sprig render hud.rs --size 1585x854 --overdraw -o hud-overdraw.png
```

To see why a frame costs what it does, capture it: `sprig::render::capture::FrameCapture::next_frame(&mut doc,
viewport, scale)` keeps the frame by value (its list, the elements it draws for, what the update did and why, every
draw in order with its clips and cost), draws it again on the CPU up to any draw, lists what shaded a pixel, and
finds what to change (`capture.findings()`). `sprig capture` prints the same for a page or a saved capture, and the
inspector's **Frame** section shows it; see [inspection](inspector.md#why-a-frame-cost-what-it-did).

```
sprig capture hud.rs --size 1585x854 -o hud.sprigcap
sprig capture hud.sprigcap --pixel 400 300 --draw 12 --png draw12.png
```

The wgpu renderer is under 900 lines over the core: the model for a backend of your own.

Under `sprig-ui`, Sprig is a workspace of crates, one per stage. They're published so it can depend on them; depend
on `sprig-ui`, which re-exports each as a module (`sprig::style`, `sprig::paint`, `sprig::gpu`, ...).

| Crate | |
|---|---|
| `sprig-ui` | Sprig: the one crate to depend on, as `sprig` |
| `sprig-dom` | The node arena, the markup parser, diagnostics |
| `sprig-style` | CSS tokens, values, selectors, sheets and the cascade |
| `sprig-jobs` | Work split across threads: rayon by default, or your engine's job system |
| `sprig-text` | Fonts, shaping and paragraph layout through Glyphux |
| `sprig-flow` | Box layout: CSS block, flexbox and grid, grown from taffy (MIT) |
| `sprig-layout` | Styles and text into boxes, laid out by `sprig-flow` |
| `sprig-image` | Images: PNG, JPEG, GIF, WebP, QOI, BMP, TGA, DDS and KTX2 decoded, block-compressed textures included, with lazy mip levels |
| `sprig-paint` | The display list and the CPU reference renderer |
| `sprig-render` | The GPU renderer's core: draw data and one shader, for any GPU API |
| `sprig-wgpu` | The GPU renderer on wgpu (native and WebGPU): a thin backend over `sprig-render` |
| `sprig-document` | `Document` and `Frame`: the whole pipeline |
| `sprig-im` | Immediate mode: the page built from Rust code every frame (`sprig::im`, feature `im`) |
| `sprig-bind` | Data binding: text, classes and attributes that follow values in Rust (`sprig::bind`, feature `bind`) |
| `sprig-components` | The markup and default theme of buttons, sliders, windows and the rest (`sprig::components`, feature `components`) |
| `sprig-widgets` | Retained widgets that follow values in Rust, with bubbling events and the `ui!` macro (`sprig::widgets`, feature `widgets`) |
| `sprig-widgets-macros` | The `ui!` and `css!` macros, used through `sprig-widgets` and `sprig` |
| `sprig-reflector` | The inspector: a page's outline, element details and problems, as data and as a panel (`sprig::reflector`, feature `reflector`) |
| `sprig-fx` | Vector effects: lines, arcs, discs and rectangles as GPU instances, with glow and light, lightning, and the effects pages name in CSS (`sprig::fx`) |
| `sprig-host` | A window for a page: GPU or native CPU rendering, reloaded live |
| `sprig-screen` | How dense a screen is, from its own report of its size (a monitor's EDID, the display's size): for `sprig-host` and the C API |
| `sprig-cli` | The `sprig` command |
| `sprig-web` | The playground's renderer for the browser, a WASI command (not published) |
| `sprig-capi` | Sprig's C API: documents, input and the render core behind a C ABI, with the generated `include/sprig.h` |

## Embedding from C

A C or C++ program uses Sprig the way it would use Dear ImGui: link one library, call it every frame, and draw
what it hands back with your own GPU code. Build the static library with `cargo build -p sprig-capi --release`,
then link `target/release/libsprig_capi.a` (`sprig_capi.lib` on Windows) and include
[`crates/sprig-capi/include/sprig.h`](../crates/sprig-capi/include/sprig.h):

```c
#include "sprig.h"

SprigDocument *doc = sprig_document_from_html(html, SPRIG_NUL);
SprigCore *core = sprig_core_new(8192); // your GPU's largest texture

for (;;) {
    sprig_document_pointer_move(doc, mouse_x, mouse_y); // and down, up, wheel, key, text
    sprig_document_update(doc, width, height, scale);   // returns what changed
    sprig_core_update(core, doc);                       // only the work that change needs
    my_backend_draw(core);
}
```

`my_backend_draw` is yours, and it's short:

1. Grow nine buffers to `sprig_core_capacity` and an R8 atlas texture to `sprig_core_atlas_size`, and, once a
   page draws an image, an RGBA8 image atlas to `sprig_core_image_atlas_size`.
2. Copy `sprig_core_atlas_writes`, `sprig_core_image_writes` and `sprig_core_writes`, then call
   `sprig_core_clear_writes`.
3. Make a texture for each of `sprig_core_targets`.
4. Draw each target's passes (`sprig_core_pass`, `sprig_core_pass_items`) with one pipeline running
   `sprig_shader_wgsl`. Translate the shader with naga or Tint if your API doesn't take WGSL. With
   `sprig_core_pass_items_trimmed` instead, an instance mostly under opaque panels drawn after it comes as
   `SPRIG_ITEM_TRIMMED` items, drawn scissored to the rectangles of it that show (`sprig_core_pass_trims`): a
   page's background between its panels is drawn there only.

The header spells out every record, binding and step, and asserts each record's size on both sides.
[`examples/c/main.c`](../examples/c/main.c) is a complete backend in plain C. It draws on the CPU, with each step
commented with what a GPU backend does there, and CI checks every frame it draws against Sprig's CPU renderer.

No call unwinds into C: a panic returns `SPRIG_ERROR_PANIC`, and `sprig_last_error` says why. Strings are UTF-8,
passed as a pointer and a length (`SPRIG_NUL` for a NUL-terminated one). Check `sprig_abi_version()` against
`SPRIG_ABI_VERSION` at startup.

The header is generated from the crate's Rust sources by `cargo run -p sprig-capi-gen`, and CI fails when the
committed copy is stale.

## Conformance

[`conform/`](../conform) holds 1,717 test pages that Chrome laid out, from Taffy's fixtures: block, flexbox, grid,
floats and more, each in four variants (border-box or content-box, left-to-right or right-to-left), 6,800 cases in
all. Sprig lays out every page and compares the border box of every element with Chrome's, to the pixel:

```sh
cargo run -p sprig-conform --release              # tables by group and variant, and what blocks the most cases
cargo run -p sprig-conform --release -- --fails   # every case that doesn't match
```

It writes `target/conform/index.html`, a page to browse the results in: pass rates by group and variant, the
warnings on the most failing cases, a searchable [CSS compatibility inventory](../conform/compatibility/README.md),
and each case with Chrome's boxes drawn over Sprig's. The inventory includes missing and excluded properties,
accepted value subsets, selectors, at-rules, functions, descriptors and grammar definitions from a pinned W3C
Webref snapshot, plus separate Sprig additions and behavior differences. The fixture pass rate measures layout
boxes only, not overall CSS compatibility. CI runs it on every push, with the tables in the run's summary and the page as an artifact.
[`conform/passing.txt`](../conform/passing.txt) lists the cases that pass, and `cargo test` fails when one stops
passing; `--bless` lists the ones that pass now.

**Lottie.** [`conform/lottie/`](../conform/lottie) holds small Lottie files written for the suite, each about one
feature ([`cases.txt`](../conform/lottie/cases.txt) lists them with the frames compared and what they cover).
[ThorVG 1.1.4](https://github.com/thorvg/thorvg/releases/tag/v1.1.4) drew each at those frames, at twice its size,
into `reference/`; Sprig's CPU renderer draws them the same way and compares every pixel. A pixel counts as
different only when it's off by more than a little and outside the range of the reference's pixels around it, so
edges antialiased differently don't count; each case allows a share of differing pixels, usually half a percent:

```sh
cargo run -p sprig-conform --release -- --lottie                        # the table: each case, how much differs
cargo run -p sprig-conform --release -- --lottie --report target/lottie # and the reference, Sprig and the
                                                                        # differences of each, one above the other
```

The reference renderer is [`conform/lottie/thorvg`](../conform/lottie/thorvg/main.cpp), a Meson project building
the same pinned ThorVG release as the benchmark's. CI builds it, draws every case again, checks its drawings still
match `reference/` (`--references <dir>`) and runs the comparison, with the table in the run's summary and the
report as an artifact. To add a case, put its file in `cases/` and a line in `cases.txt`, draw it with ThorVG
(`sprig-thorvg-lottie conform/lottie <dir> --font Inter=crates/sprig-text/fonts/InterVariable.ttf`) and import the
drawings with `--bless-references <dir>`. [`lottie/passing.txt`](../conform/lottie/passing.txt) lists the cases
Sprig draws like ThorVG, and `cargo test` fails when one stops; `--lottie --bless` lists the ones that pass now.
Known differences, where Sprig draws differently on purpose, have `known` for their tolerance: they're drawn and
reported, but neither pass nor fail. They are an inverted mask whose opacity fades (Sprig fades what's outside the
hole, as the spec's Mask section has it; ThorVG fades the hole) and a turning image layer (ThorVG blurs its edges; Sprig keeps them
sharp). What ThorVG leaves out (twist, merge paths, mask feathering) has no case here; Sprig's own tests cover it.

The specification's [JSON schema](../conform/lottie/spec/lottie-1.0.1.schema.json) is in `conform/lottie/spec/`
(Community Specification License 1.0; see its [NOTICE](../conform/lottie/spec/NOTICE)). A test walks it and checks
every object type, property and enumeration value against what the reader knows, and prints the coverage per
section: `cargo test -p sprig-paint coverage -- --nocapture`.

## Benchmarks

[`bench/`](../bench/README.md) builds the same scenes in Sprig, Dear ImGui and egui (an idle dashboard, hover, live
numbers, a theme switch, a resize, a start and a grid of animated spinners) and measures each frame's CPU time, with its upload to the GPU
done the same way for every library, its allocations and the bytes it hands the GPU. A start from nothing is held to a
33 ms budget for its first frame rather than raced: an app starts once, and every frame after counts. The numbers come from CI runners, losses included: the README has the latest, and the
[performance history](https://azazel-labs.github.io/Sprig/history/) every release on every runner.

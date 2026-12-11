# Sprig design

Sprig is a UI system that is fast first, written by agents as much as by people, and styled with the parts of HTML
and CSS we can make run fast. It runs in native apps, inside game engines, and in the browser.

## Goals

- **Fast.** The bar is the fastest UI libraries there are, immediate-mode ones included: Sprig should beat Dear ImGui
  on every benchmark we publish, in CPU time per frame. A frame where nothing changed costs nothing, and a running
  animation costs the CPU nothing either. A change costs work in proportion to what it touched, not to the size of
  the tree. Steady state allocates nothing per frame.
- **Beautiful.** Exact analytic antialiasing on every edge, gradients without banding, true Gaussian shadows, crisp
  text at every size, and motion that is smooth because it never waits on the CPU.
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

- Web compatibility. No JavaScript DOM API, no quirks, no `display: table`, no arbitrary selectors. Sprig follows
  the standards where it implements them, so pages lay out as a browser's do, but it isn't a browser.
- An editor. Agents and text editors write the source; Sprig renders it and reports what it couldn't use.

## Pipeline

<img alt="How a frame is made. Three threads. The window thread takes the system's events (pointer, keys, up to eight gamepads, touch and pen, IME, file drops) and sends them on as input. The page thread owns the Document and runs four stages: parse (sprig-dom) into a node arena, style (sprig-style) into computed styles, layout (sprig-layout, sprig-flow and Glyphux) into boxes, and paint (sprig-paint) into a display list of records kept per node; each stage runs only over nodes whose dirty bit is set, and sprig-jobs splits big batches of text across workers. The changes cross to the render thread as a FrameDelta. The renderer applies it to its Mirror, uploads only the ranges that changed, and draws from a GPU scene of instance records, atlases of MSDF glyphs, images and paths, and animation tracks driven by the clock. Nothing crosses back from the GPU to the CPU. The same display list paints on the CPU reference for deterministic PNGs that the GPU's output is compared against." src="pipeline.svg" width="100%">

Each stage keeps its output and a dirty bit per node. A change to a class marks style dirty on the nodes the change
can match; a style change that alters geometry marks layout dirty up to the nearest layout boundary; anything that
moves or repaints marks paint dirty. A frame runs only the stages with dirty nodes, only over those nodes.

The CPU owns the document: tree, styles and layout, which change only when something happens. The GPU owns what
gets drawn, which changes every frame while anything moves. Nothing crosses back from the GPU to the CPU.

### Threads

The two sides run on threads of their own, as engines run their render thread apart from the game's. A
`Document` (parse, style, layout, paint) is `Send`: it lives on whichever thread the host gives it, so the thread
that runs the game loop and reads input need not lay out anything. The renderer is `Send` too and needs nothing of
the document's while it works:

- **Glyph outlines** come from a `GlyphSource`. The `TextEngine` is one; a `Glyphs` is another, holding the fonts'
  data (shared, not copied) and the outlines it has loaded. Fonts are only ever added to an engine, so a renderer's
  `Glyphs` keeps in step by taking the ones added since it last looked.
- **Frames** cross as a `FrameDelta`: after an update, the commands it changed (a patch's ranges, or the whole list
  when it was built again), their glyphs, the canvas, clock and transitions, and the fonts the engine gained, copied
  out. The renderer's thread applies it to its `Mirror`, its own copy of the list and glyphs, then patches or
  prepares from that. Neither thread waits on the other while it works; recording and applying cost what changed,
  and a pair of deltas sent back and forth keeps its buffers, so a steady stream of frames allocates nothing.

Deltas are applied in order, none skipped: a missing one would leave the copy wrong, so `Mirror::apply` checks the
list's length and font count and panics on a gap rather than drawing something stale.

`sprig view` runs this way by default, as a pipeline of three threads. The window's thread only takes the
system's events and sends them on as input. The page's thread owns the document: it applies input (hit tests,
focus, typing, scrolling), watches the page's files, updates and records a delta when something changed. It sends
nothing when nothing did, unless the system asks for the window again. The render thread applies deltas, uploads
and presents. If deltas queue up behind a slow present, it takes them all in and draws once. It hands deltas back
after presenting, so with two in flight the display's vsync paces the page and a fast page can't starve the present.
A reload resets the render thread's mirror and the renderer's glyphs (`forget_glyphs`), because the new document's
text engine numbers its fonts afresh.

Within an update, a big batch of like work is split across threads too: thousands of texts changing at once are
each checked and shaped on a worker. A document splits with a `Pool` of `Jobs` (`sprig-jobs`): rayon's global
pool by default (feature `threads`), an engine's own job system through the one-method `Jobs` trait, or the
calling thread alone (`Pool::serial`). A batch runs as a few runs of at least a set size, each with a worker of
its own (a text worker is a shaper on the engine's shared fonts), so small changes never leave the thread, and
the results are applied in order afterward: the frame is the same however many threads made it. A job system only
has to run a batch and return when it's done, so the work borrows the document and Sprig needs no `unsafe`. What a
worker can't do (text that needs the platform's fonts, or runs right to left) it leaves for the engine to do after.
Waking a pool's threads costs about what laying out a thousand numbers does, so a run is 2048 texts: a table of a
thousand stays on the calling thread, which lays them out on the engine as before.

## Where each piece comes from

| Piece | Source | How |
|---|---|---|
| Node tree, events, invalidation | slate-rs (ideas) | Re-implemented as a generational arena with dirty bits; slate-rs's `Reply` deferred effects and snapshot-then-route event handling carry over. Its `Rc<RefCell>` tree and compile-time `ui!` macro don't. |
| Layout | [taffy](https://github.com/DioxusLabs/taffy) 0.16 (code) | Copied whole into `sprig-flow` (MIT, its notice kept): CSS block, flexbox and grid, tested against browsers, with its own layout cache. Sprig's own from there, cut to what Sprig lays out with, its lengths plain integers rather than tagged pointers, so it can be changed to pool its scratch and fit how Sprig caches. |
| Threads | [rayon](https://github.com/rayon-rs/rayon) (dependency, feature `threads`) | The default `Jobs`: a batch's runs on rayon's global pool. Everything else about splitting work (how big a run is, which worker it gets, applying results in order) is Sprig's, so a host's own job system runs the same batches. |
| Shaping and glyphs | Glyphux | HarfRust shaping, bidi and line breaking through `glyphux-gpu`; MSDF glyphs from its atlas on the GPU. Sprig adds what UI text needs on top: caret, selection, ellipsis, a shaping cache, atlas pinning, and a small-size path for crisp body text. Fonts are the built-in Inter and what the host adds; with system fonts on, also the installed fonts, found by a scan of the platform's font directories that reads only each file's name, OS/2 and fvar tables, once per process, and loaded when a page first names them. A paragraph with a glyph its fonts lack is laid again with the platform's fallback fonts. |
| Analytic antialiasing | rtvr (shapers) | The trapezoid-CDF coverage math, the Jacobian clamp and the rounded-rect, border and dash evaluators move into a UI-specific paint layer with compact instances, y-down coordinates, retained per-node instance ranges and a clip stack that intersects. rtvr itself is too heavy (256-byte instances, full re-record each frame) to use as-is. |
| CPU reference renderer | rtvr, Speedline (the method, no code) | A CPU rasterizer that paints the display list exactly; GPU output is image-compared against it, and agents get deterministic PNGs from it. |
| Animated vector content | Speedline (planned, M5; not a dependency yet) | A `<scene src="card.pvs">` element, parsed today but reported as planned: Speedline would run the scene's timelines, state graphs and bindings, and its prepared frames are drawn into the element's box. |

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
| `canvas` | Where the host draws (see Drawing with the host); its children are fallback and aren't rendered |
| `svg`, `g`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `defs`, `linearGradient`, `radialGradient`, `stop`, `clipPath`, `symbol`, `use` | Vector drawing (see Vector drawing) |
| `lottie` | A Lottie animation (`src`, `loop`), sized like an svg (see Lottie); its children are fallback and aren't rendered |
| `img` | An image (`src`) |
| `input` | One line of text entry, edited by each user apart (`value`, `placeholder`, `maxlength`, `type="password"`; see Status) |
| `textarea` | Text entry over several lines, wrapped and scrolled, edited by each user apart; its text is its starting value (`placeholder`, `maxlength`; see Status) |
| `scene` | A Speedline `.pvs` scene (M5) |

Attributes: `id`, `class`, `style` (declarations), `src`, `alt`, `value`, `placeholder`, `maxlength`, `type`, `disabled`, `hidden`, `tabindex`,
`draggable`, `drag-type`, `drag-value`, `drag-image` and `dropzone` (drag and drop; see [input](input.md)),
`data-*` (for scripts and selectors), `navkeys="app"` (the arrow keys, Home and End inside it are the app's
widget's, logged as `Key` events, rather than moving the focus; see [input](input.md)), and `on<event>` naming a
script handler. In an `svg`: `viewBox`,
`preserveAspectRatio`, `width`, `height`, shape geometry (`d`, `x`, `y`, `rx`, `ry`, `cx`, `cy`, `r`, `x1`–`y2`,
`points`), `transform`, `href` (a use's target), `clipPathUnits`, and the presentation attributes `opacity`,
`fill`, `fill-rule`, `fill-opacity`, `stroke`, `stroke-width`, `stroke-linecap`, `stroke-linejoin`,
`stroke-miterlimit`, `stroke-opacity`, `clip-path` and `clip-rule`. Those are CSS
properties too (inherited), and an attribute is a declaration below every author rule, as in SVG.

### Selectors

Type, `.class`, `#id`, `*`, `[attr]` and `[attr=value]`, compound selectors (`button.primary`), descendant (`a b`) and
child (`a > b`) combinators, selector lists, and the pseudo-classes `:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, their per-user forms `:hover-by(n)`, `:active-by(n)`, `:focus-by(n)`, `:focus-visible-by(n)` and `:focus-within-by(n)`, `:disabled`,
`:first-child`, `:last-child`, `:only-child`, `:nth-child(an+b)`, `:nth-last-child()`, `:nth-of-type()`,
`:nth-last-of-type()`, `:first-of-type`, `:last-of-type` and `:only-of-type` (`odd`, `even`, `3`, `2n+1`, `-n+3`; the
`of S` form is left out), and for drag and drop `:dragging`, `:drop` (`:drop(valid)`) and `:drop(active)`. No sibling combinators: they make one change dirty arbitrarily many nodes across the tree.
The structural pseudo-classes cost less: a child coming, going or moving restyles its parent's subtree, and only
while some rule uses one.

`:not()`, `:is()` and `:where()` accept lists of compound selectors, with nesting up to 32 levels. `:not()`
and `:is()` take the specificity of their most specific argument, whether it matched or not; `:where()` adds
none. `:is()` and `:where()` discard invalid arguments while keeping valid ones, with a diagnostic for each
discarded argument; an invalid argument invalidates the whole `:not()` rule. Arguments cannot contain
combinators or pseudo-elements. These functions can appear in any compound, including before `::before` or
`::after`. Changes to nested class, ID, attribute, interaction and structural tests invalidate the same elements
as ordinary selector tests. Positive alternatives retain the class/ID/type rule index; negation uses no such
shortcut unless another part of the compound provides one.

### Properties

| Group | Properties |
|---|---|
| Box | `display` (`block`, `flow-root`, `flex`, `grid`, `none`), `position` (`static`, `relative`, `absolute`, `fixed`), `z-index`, `inset`, `top`/`right`/`bottom`/`left`, `width` and `height` (lengths, `auto`, `min-content`, `max-content`, `fit-content`, `stretch`), `min-*`, `max-*`, `aspect-ratio`, `box-sizing`, `overflow` (`visible`, `hidden`, `scroll`), `scrollbar-width` (`auto`, `thin`, `none`), `scrollbar-color`, `float` (`left`, `right`), `clear` (`left`, `right`, `both`), `contain` (`layout`, `paint`, `content`; `style` is accepted and has nothing to scope) |
| Spacing | `margin`, `padding`, and their sides; `gap`, `row-gap`, `column-gap` |
| Flex | `flex`, `flex-direction`, `flex-wrap` (with `balance`, which shares items out so the longest line is as short as it can be), `flex-line-count`, `flex-flow`, `flex-grow`, `flex-shrink`, `flex-basis` (with `content`), `justify-content`, `align-items`, `align-self` (`self-start` and `self-end` follow the item's own `direction`), `align-content`, each with `safe` or `unsafe` before a positional keyword |
| Grid | `grid-template-columns`, `grid-template-rows` (with `[line names]`), `grid-template-areas`, `grid-template`, `grid-auto-columns`, `grid-auto-rows`, `grid-area`, `grid-column`, `grid-row` (by number, name or span), `grid-auto-flow` |
| Paint | `background` / `background-image` (any number of layers) / `background-color`, `background-size` (lengths, `auto`, `cover`, `contain`), `background-position` (one or two values), `background-repeat` (`repeat`, `no-repeat`, `round`, `repeat-x`, `repeat-y`), `linear-gradient()`, `radial-gradient()`, `repeating-linear-gradient()`, `repeating-radial-gradient()`, `conic-gradient()` (`from`, `at`, stops at angles or percentages), `repeating-conic-gradient()`, `url()` images (loaded as an `img`'s `src` is; `image-rendering` applies), `border`, `border-width`/`-color`/`-style` (`solid`, `dashed`, `dotted`, `double`, `groove`, `ridge`, `inset`, `outset`) per side, `border-radius` per corner, `box-shadow` (outer and inset), `outline`, `outline-width`/`-style`/`-color`/`-offset`, `opacity`, `isolation` (`auto`, `isolate`; see Opacity), `filter` (`blur()`, `brightness()`, `contrast()`, `drop-shadow()`, `grayscale()`, `hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()`; see Filters), `color`, `clip-path` (`url()`, `inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`) |
| Text | `font` (style, weight, size, line height and family), `font-family`, `font-size`, `font-weight`, `font-style`, `line-height`, `text-align` (with `-webkit-left`, `-webkit-right`, `-webkit-center`), `direction` (`ltr`, `rtl`, and the `dir` attribute; boxes and start/end alignment mirror, but there is no bidi reordering within a line), `letter-spacing`, `white-space` (`normal`, `nowrap`, `pre`), `overflow-wrap` (and `word-wrap`: `normal`, `break-word`, `anywhere`), `word-break` (`normal`, `break-all`, `break-word`; `keep-all` reads as `normal`), `text-overflow: ellipsis`, `text-transform` (`none`, `uppercase`, `lowercase`, `capitalize`), `text-decoration` (`-line`, `-color`, `-style`: `solid`, `double`, `dotted`, `dashed`, `wavy`), `text-shadow` |
| Motion | `transform` (2D: `translate`, `scale`, `rotate`, `skew`, `matrix`, with their X and Y forms), `transform-origin`, `transition` (`-property`, `-duration`, `-delay`, `-timing-function`, `-behavior`) on `color`, `background-color`, `border-color`, `opacity` and `transform`; later on the other properties that don't change layout: `box-shadow`, gradient stops, `border-radius` (see Animation) |
| Misc | `cursor`, `pointer-events`, `touch-action` (`auto`, `none`, `pan-x`, `pan-y`, `pinch-zoom`, `manipulation`), `user-select` (`auto`, `none`, `text`), `visibility` |

Values: every CSS length unit (`px`, `%`, `em`, `rem`, `ex`, `ch`, `cap`, `ic`, `lh`, `rlh`, `vw`, `vh`, `vmin`,
`vmax` and their `s`/`l`/`d`/container forms, the absolute units), `fr` (grid), `auto`, numbers; `calc()`, `min()`,
`max()` and `clamp()`; colors as `#rgb`, `#rrggbb(aa)`, `rgb()`, `rgba()`, `hsl()` and named colors;
`var(--name, fallback)` and custom properties for theme tokens. Every supported property also takes the CSS-wide
keywords `inherit`, `initial`, `unset` and `revert`, alone as its value. Shorthands apply the keyword to each
longhand, in cascade order. `inherit` copies the parent's computed value (relative lengths become pixels,
percentages remain percentages); `initial` restores the property's initial value; `unset` inherits inherited
properties and initializes the others. On custom properties, `initial` removes the value, enabling a `var()`
fallback, and the other keywords inherit it. Sprig treats `revert` as `unset`, rather than rolling back to its
user-agent sheet as a browser would. `revert-layer` and the `all` shorthand aren't supported.

Math functions fold at parse to a plain length when they have one unit, and otherwise to an interned program. Units
that aren't percentages resolve when the style is converted for layout. One with a percentage goes to sprig-flow as a
handle: a linear one (pixels plus a fraction of the basis, which is most) carries both numbers in the handle, so
resolving it is a multiply-add; any other names an entry in a per-element list that layout keeps beside the tree.
Viewport units are pixels in layout's styles, so a resize converts again the styles of the elements that have
them, and nothing else.

Not in v0: 3D transforms, `@media` (except a later
`width` query), `!important`. `display: table`
isn't planned. The Milestones list where the rest land.

## Performance rules

- **Unchanged frame: no work.** No style, layout, paint or upload runs when nothing is dirty; the host presents the
  last frame or doesn't redraw at all.
- **Computed style is a compact struct**, not a property map. Selector matching runs only on style-dirty nodes, with
  rules bucketed by their rightmost id, class and tag.
- **Layout is incremental.** The sprig-flow tree lives between frames: an element whose style changes its geometry gets
  its new sprig-flow style, and only what it reaches is measured again. Text is shaped once and kept, keyed by its text,
  runs and line height but not its width: it's reused at any width it fits in unbroken, aligned any way.
- **A block that only stretches resizes without layout.** When everything in a block stretches across it (auto
  width, fixed margins and padding, text that no longer wraps) or is a leaf as wide as its content with room to
  spare (a button), the block keeps a record of its last layout. Given another width the record holds for, it is
  laid out from that: the boxes in it stay where they are and widen or narrow with it. A resize of a page of cards
  then lays out the grid, not every card.
- **A box of only text is one layout node.** A block holding just inline content, and a flex row whose one item
  would be its text (a button's label, a centered caption), are laid out as their text: sprig-flow measures it inside
  the box, and the text is placed where block or flex layout would put it. Labels are most of a UI's boxes.
- **A grid of like columns skips sprig-flow's grid layout.** Most grids are a run of equal columns (`repeat(4, 1fr)`,
  `repeat(6, 40px)`) filled row by row with items that take their place and size from it. Sprig lays those out
  itself: a column share, one height per row, each item at its cell. It works the numbers out in sprig-flow's order and
  hands any other shape to sprig-flow (spans, margins, set row sizes, centering, an item too wide for its share, rows
  that a min- and a max-content height would size apart). A test lays grids out both ways and expects the same
  boxes to the bit.
- **Intrinsic sizes ask for no more than they need.** A width asked for alone (a grid's fr columns, a flex row's
  minimums) is a text's widest word, not a paragraph wrapped there for a height nobody reads; sprig-flow's cache keys
  don't tell such questions from whole ones, so they're answered outside it. Block layout reads no available
  height, so a block's questions that differ only there share one cache entry.
- **Memory is reused, not reallocated.** Shaping entries, leaf contents, layout results and computed styles that a
  pass replaces are kept and filled again by the next, once nothing else holds them. Layout's working lists come
  from per-thread pools. A display list's glyphs are all in one buffer, each glyph run a range of it: a patch
  rewrites a run in place when it has as many glyphs as before and adds it at the end otherwise, and the list is
  built again (without the glyphs no run holds) once those are more than its runs hold, and more than 16k.
- **Paint is retained on the GPU.** Each node owns a range of instance records in the GPU scene; repainting a node
  uploads its range and nothing else. Batching may reorder items that don't overlap, so boxes and text don't
  alternate draw calls.
- **Text that changes every frame skips layout** when its box can't change size (a fixed width, or tabular digits in
  a box sized for them): it is reshaped from the shaping cache and its glyph records are replaced. Live numbers are
  where immediate-mode UIs are strongest, so this path has its own benchmark.
- **Measured in CI.** See Benchmarks.

## The GPU scene

What Sprig draws lives on the GPU between frames, the way a GPU-driven renderer keeps a game scene resident. The
CPU sends changes; the GPU does the per-frame work.

**Core and backends.** Everything but the GPU calls is in `sprig-render`, which knows no GPU API: it builds and
patches the records, packs the atlas (its coverage waits in memory, as rectangles), plans the passes and their
textures, and lists every write as a byte range of its own copy of a buffer, with the room each buffer needs. A
backend owns the buffers, the textures and one pipeline: it grows what the core says to, copies the writes, and
replays the passes. `sprig-wgpu` is that backend on wgpu; an engine's renderer (a console's, Unreal's) is another,
on the same records and the same WGSL shader, translated. A write names a range rather than carrying bytes, so the
core copies nothing extra, and a backend may make several calls before it copies.

**What's resident:** instance records (one per fill, border, shadow or glyph run, each compact and fixed-size),
transforms (one per node that has or animates a transform, with its parent's index), clips, animation tracks,
gradient stops, and the Glyphux glyph atlas. A record refers to its transform and clip by index, and any animatable
field of a record can refer to a track instead of holding a value. A record is in three parts: 32 bytes every
instance has (its rectangle, kind, clip, transform and one more word), its color in a buffer of colors alone, and
for anything but a plain glyph 64 bytes more in a storage buffer that the extra word indexes. A text glyph's extra
word is its atlas corner, so it is 36 bytes, and a page of changing numbers uploads little more than a third of
what a single wide record would cost.

**What the CPU does per frame:** write the time, the viewport and the scroll offsets into one small uniform block,
upload the records of nodes whose paint is dirty, and submit the same few dispatches and draws. With no dirty nodes,
that's a few dozen bytes and no allocation, however many animations are running and however large the page is.
The CPU keeps no copy of the records, only the allocator that assigns each node its range.

**What the GPU does per frame:**

1. Evaluate tracks at the frame's time.
2. Compose transforms down the tree (parents precede children in the buffer, so one pass per depth level, or one
   pass with a shallow tree).
3. Cull: records are grouped into clusters per subtree, each with a bounding box that covers its animation's whole
   path. Clusters outside the viewport or their clip are skipped whole, then records within the visible ones.
   Scrolling changes an offset in a transform, so a scroll is a uniform write and a re-cull.
4. Draw the visible records with analytic coverage in painter's order.

M1 does steps 1 and 4 in the vertex shader with instanced draws, and culls clusters on the CPU. Steps 2 and 3 move
to compute with scrolling in M3, and when the benchmarks show overdraw or draw-call cost, the draw step becomes tile
binning and shading: compute bins visible records into 16×16 tiles in paint order, and each tile walks its list once,
blending in registers, with a fast path for tiles one opaque fill covers entirely. Opacity groups then become a
per-tile stack instead of an offscreen layer. The record format doesn't change between these steps, so M1 defines it
with transform, clip and track indices from the start.

**What doesn't carry over from game scenes:** there's no level of detail for a UI, and no depth-tested visibility
buffer, because UI drawing is ordered translucent compositing: tiles keep a painter's-order list instead of a
nearest-surface winner.

**Drawing with the host.** A game or app draws its own content in a `canvas` element's box, between Sprig's
drawing: UI, then a forward-rendered model, then more UI over it. The canvas paints a `Host` command at its content
box, in paint order with everything else, and the GPU renderer's `render_with` stops there and hands the host the
command encoder, the target, the content box (its viewport) and a scissor; the host records its own passes, with
its own pipelines and depth buffer, and Sprig draws the rest of the page on top. A rectangular canvas is drawn
straight into the pass it's in, so it costs one render pass break and no copy, and moving it costs no upload. A
rounded canvas, or one in a rounded clip, gets a texture of its own, which Sprig composites with the canvas's
corners and clips at full antialiasing, as it does an opacity layer; so does one inside an element's `opacity`,
whose composite is faded, and in an isolated opacity layer the host draws into the layer's texture, so the layer's
opacity applies to it too. Every texture the host sees has the renderer's format.
The CPU reference asks the host for an image of each canvas's pixels and draws it the same way, so host content
is image-compared too.

**Opacity fades what's drawn; a layer is opt-in.** CSS's `opacity` always draws the element and what it holds into
a layer and composites that at its opacity, which costs a pass and a texture each, and a browser's compositor hides
that cost behind dedicated layers. Sprig doesn't: an element's `opacity` is a `PushOpacity`, which multiplies the
alpha of everything drawn inside it (nested ones multiply), so a thousand fading tiles cost no more than a thousand
tiles. The price is that what overlaps inside shows through itself: two children at full alpha, under an
`opacity: 0.5`, draw their overlap darker than a browser would. An element whose contents must fade as one (a
card whose parts overlap, a group being cross-faded) takes `isolation: isolate`, and then its `opacity` is a
`PushLayer`, drawn as CSS draws it. A color's own alpha (`rgb(0 0 0 / 50%)`) is the third kind, and touches neither.
On the GPU a fade is a record in the clip buffer: no clip, its opacity, and the transition of its opacity, if one
runs; every instance already names its clip, and the vertex shader multiplies the fades along the chain (a mask's
own drawing starts again from none, so what it masks isn't faded twice). A changed opacity rewrites that record and
nothing inside it. The CPU reference multiplies the same alphas into its coverage.

**Layers share textures.** Isolated opacity layers, masks and what they mask draw into textures before they're composited,
but not one each: the render core packs the layers at one depth (how many layers enclose them) into one texture, a
rectangle each, and the backend draws all of them in one render pass, switching only the scissor and the uniforms
between them. A page of a dozen masked animations costs two render passes, not two dozen, and the textures come
from a pool that keeps them across frames. A layer with a canvas in it keeps a texture of its own, as the host
drawing there may assume. Their memory is capped: once a frame's layers and masks hold
`RenderCore::set_layer_budget`'s texels (32 million to begin with, 128 MiB), an isolated layer opened after that is
drawn as a plain fade instead, overlaps showing through, so a page of many isolated layers in motion, each covering
its clip, costs at most that much and doesn't run the GPU out of memory.

**Filters are passes the size of the element.** `filter` draws the element into a layer of its own, covering what
it draws, grown by as far as the filter carries it and cut to what can show. The element isn't clipped or faded
there by what clips it: the result is, when it's composited. Each function is a 4x4 matrix over premultiplied
color, as CSS defines them, except `blur()` and `drop-shadow()`. Linear steps commute with a Gaussian blur, so a
run of them between drop shadows folds into one blur (sigmas add as squares) and one matrix. The matrix rides on
the composite that reads the run's last pass, so `filter: grayscale(1)` is one layer and one composite. A blur
is two more passes, along x then y, each reading the one before (taps out to three sigmas, 512 pixels at most),
and a drop shadow is a pass that composites the content blurred and moved, in its color, and the content over it.
Values are clamped once per run, where browsers clamp after each function: a difference only where a run pushes
a channel past its range and back. The CPU reference draws the same steps with the same taps. A filter's
function list changing redraws its pass's commands; one turned on or off builds the list again. Its value
doesn't transition yet (it changes at once).

`backdrop-filter` runs the same steps over what's under the element, in the border box, under its background
and cut to its rounded shape. What's under it is everything in its pass's target by then: the page, the host's
drawing in canvases, effects, and what was in the target before the page (the engine's frame, or the backdrop
the host clears to); a layer's insides when the element is in one. Its pass covers the box's clip grown by as
far as the steps reach, and is late: it and the steps' passes are drawn when the pass under it reaches a
`PassItem::Backdrop`, which ends the render pass, copies that rectangle of the target into the backdrop's pass,
draws the steps' passes, and goes on drawing over what the target holds. The result composites into the pass,
inside the box's clip and fades. The target has to allow copies out (`COPY_SRC`); a host's that doesn't shows
nothing under the glass. The CPU reference reads its own drawing, the backdrop color and the host's canvas
images in it.

**Vector drawing.** An `svg` is a box like a `canvas`: a block whose children aren't laid out. It's sized by
CSS, then by its `width` and `height` attributes, with its `viewBox`'s aspect ratio filling in a missing side,
and 300 by 150 with none of those. Its shapes paint in its content box, after its background and inside its clip
(the UA sheet gives it `overflow: hidden`, as browsers do), through the viewBox fitted by `preserveAspectRatio`.
Each fill or stroke is one `Path` command: a path in its own units, a transform to the page, a fill rule or a
stroke, and a brush: a color, or a shared gradient as a matrix from the path's own units to the gradient's unit
space (where a linear gradient runs along x and a radial one out to the unit circle, from its focal point), a
spread method and stops. In the path's units, moving or scaling the command leaves the gradient as it is. `url(#id)` resolves when the svg paints: the id in the svg, then in the page, its `href` chain followed
for stops and attributes, `objectBoundingBox` coordinates taken from the shape's bounds (cached with its parsed
attributes), and the opacities multiplied into the stops. The mask is the same as for a color; only the paint
differs, so the GPU's instance carries the matrix and a stop range where a color would be. Curves are flattened to a tenth of a device pixel, strokes are outlined (miter, round and
bevel joins; butt, round and square caps; dashes, restarting on each subpath, up to eight lengths) before the transform so a stretched stroke stretches as SVG's does, and
the outline is filled with the same signed-area rasterizer as glyphs. The mask is cached by the path's content
hash, the transform's linear part and a quarter-pixel offset, and the GPU renderer draws it from the glyph atlas
as one instance, so a path costs what a glyph does and the CPU and GPU agree to the pixel. Moving a drawing
reuses its masks; scaling or rotating it rasterizes new ones. `currentColor` is the shape's CSS `color`, so a
hover rule recolors an icon with a paint-only patch, and so does one that sets `fill` or `stroke`. Each element's parsed attributes are kept, keyed by a hash
of the attributes, so a repaint doesn't parse again. This is the base Lottie animation builds on.

**Clip paths and reuse.** `clip-path` clips a box, or an svg element, to a shape. On a box, `inset()` and
`circle()` are rounded-rectangle clips, exact and as cheap as `overflow: hidden`. `ellipse()`, `polygon()`,
`path()` and `url(#id)` are a `PushClipPath`: the union of a few paths, each with its fill rule, and a transform
to the page. The CPU rasterizes them into one coverage mask, cached by content like a shape's, and multiplies it
into everything inside; the GPU puts the same mask in the atlas, and a clip record that points at it, sampled the
way the CPU samples it. A `clipPath`'s shapes are in the user space of what it clips (a box's is its border box,
in pixels from its corner), or in its bounds with `clipPathUnits="objectBoundingBox"`. `use` draws the element
its `href` names, moved by `x` and `y`, inheriting the use's paint where the target doesn't set its own; a
`symbol` draws in a viewport the use's size, and a nested `svg` in its own `x`, `y`, `width` and `height`, both
clipped to it. Uses nest up to eight deep, so one that names itself stops. A group's `opacity` fades what it draws
(see Opacity) when it draws more than one shape, or is a layer with `isolation: isolate`, and multiplies into the
colors of one that doesn't. A box that draws something from
another svg (a use, a `url()` clip, a gradient) is noted in the paint index, and a change in any svg repaints
those boxes too.

**Masks.** A `mask` is a content mask, `PushMask`, its drawing, `MaskContent`, what it masks, `PopMask`, inside a
clip to its region: an svg `mask`'s `x`, `y`, `width` and `height` (by default 10% past the masked element's
bounds on each side), or a box's border box. An svg `mask` draws its children, in the masked element's user space
or (`maskContentUnits="objectBoundingBox"`) its bounds, and masks by their luminance unless `mask-type: alpha`;
a gradient `mask-image` masks a box by its alpha. A group's or a use's bounds are the union of what it draws, so
`objectBoundingBox` masks, clip paths and basic shapes work on them too. A mask with an empty region still opens,
showing nothing, so the commands keep their shape as it changes; on a box, a mask whose region or kind changed
rebuilds, and a change to what it draws patches like any other command. On the GPU, the two halves are passes the
size of the region, so a patch can move what's in them. The atlas that paths and glyphs share starts at 2048 texels
on a side and doubles, up to the device's limit, when a page fills more than half of it.

**Svg text.** Paint, not layout, sets svg text: a `text` element's characters, and its `tspan`s', with white space
collapsed, are shaped by the page's text engine in segments, a new one at each `tspan` that sets `x`, `y`, `dx` or
`dy`. A segment that sets `x` or `y` starts a chunk, which `text-anchor` places by its advance; `dominant-baseline`
moves each glyph by its font's ascent and descent. A run of glyphs filled with a color, in a drawing that's only
moved and scaled, is a `Glyphs` command at the scaled size, drawn from the glyph atlas like the page's text;
anything else (a gradient, a stroke, a rotation or skew) draws the glyphs' outlines as one path per run, through
the same code as a shape. Text inside an svg changes its svg's drawing, not the layout, so editing it repaints the
svg in place.

**Lottie.** A `lottie` element is a box like an svg's: sized by CSS, then its `width` and `height` attributes,
then 300 by 150, with the animation fitted into its content box and centered (as web players do, it has no size
of its own). The JSON is parsed once, by Sprig's own reader, into a model of layers, shape items and animated
properties; drawing a frame evaluates that model and emits `Path` commands with brushes, the same commands an
svg makes, so masks, gradients and the GPU path cache are shared. Paths that aren't animated are built once at
load. Keyframes ease along their cubic Bézier (Newton's method, then bisection), hold, and follow motion paths by
arc length; layer transforms compose anchor, scale, skew, rotation and position, through parents; precomps
recurse with their own start, stretch and time remap. Each fill or stroke draws the shapes before it in its group
and the groups around it, in the paint's coordinates, so a group's transform carries a stroke's width with it.
Trim paths cut the flattened shapes, one at a time or as one, at device resolution. The document keeps a clock:
`set_time` marks the lottie elements whose frame moved, and the next update repaints their commands in place, the
same patch a hover makes (a frame that adds or drops a shape rebuilds the list). `is_animating` tells the host to
keep drawing, and `sprig view` advances the clock every frame while it's true. Layer opacity multiplies into
colors, as on a single svg shape. A layer's masks are a `PushClipPath` around its commands: its mask paths in
order, each adding, subtracting, intersecting or differencing (lighten and darken are union and intersection),
inverted or not, at its opacity. They start from nothing when the first adds, and from the composition's frame
otherwise; the frame also bounds an inverted mask. On the GPU, a tick that changes a mask rewrites its clip
record in place and rebuilds the instances inside it, so an animated mask doesn't upload the page again.

A track matte is a content mask: `PushMask { luminance, inverted }`, the matte layer's commands, `MaskContent`,
the matted layer's, and `PopMask`. Each half draws into a layer of its own, and the second is composited where
the first's alpha (or the luminance of its premultiplied color, CSS Masking's) says, or where it doesn't when
inverted. On the GPU both halves are passes the size of the clip they're in (the `<lottie>` box), not of what
they drew, so a tick that moves a shape inside a matte patches its instances like any other.

**Transforms.** A box with a `transform` wraps its commands (shadows to children) in `PushTransform` and
`PopTransform`. The matrix maps the box's coordinates to its parent's, about `transform-origin`, and renderers
compose the ones that nest. Both renderers evaluate every item in its own coordinates: each device pixel's center
is mapped back through the inverse, so gradients, dashes, shadows and corner radii are exact at any angle. Edge
coverage comes from the signed distance scaled by the transform's area scale (the square root of its
determinant), and a transform that only moves keeps exact area coverage. Glyph and path masks are filtered
bilinearly through the transform, as a browser's compositor does while it animates one. A clip records the
transform it was pushed under; an isolated opacity layer stays in page pixels. On the GPU each transform is a 64-byte
record (forward, inverse, scale) that instances and clips refer to by index, so changing a transform rewrites that
record and the ones nested in it, not the instances inside, unless a clip, layer or canvas inside it had bounds
worked out through it. Hit testing maps the pointer through each transform on the way down.

**Hit testing stays on the CPU,** from the laid-out boxes and a spatial index. When the pointer is over something
that's animating, the CPU evaluates that element's tracks at the event's time (see Animation). There's no GPU
readback anywhere in the frame loop, because a readback stalls the frame or answers a frame late. Inside a line,
the pointer is over the innermost inline element whose glyphs it's on, so a link in a paragraph takes the hover,
the hand cursor and the click.

## Animation

A running animation never goes back through style, layout or paint. Interpolating values on the CPU is cheap; what
costs is pushing each changed value back through the pipeline and re-uploading it. So in Sprig an animation is data
on the GPU, evaluated from the frame's time.

**Tracks.** A transition or animation becomes one track per animated field: the field, the from and to values (or
keyframes), the start time, duration, easing, iteration count, direction and fill mode. Starting a transition writes
one track and points the record's field at it; the CPU doesn't touch it again until it ends. `cubic-bezier()` and
the named easings are evaluated on the GPU by solving the curve with a fixed 20 halvings, the same steps as the CPU
evaluator, so the two agree to within rounding. Hosts draw every frame anyway; a frame with nothing but the clock
moving writes those four bytes and draws.

**What's built.** Transitions of `color`, `background-color`, `border-color` (the four sides together),
`opacity` and `transform` (see Transforms, below). When a restyle changes one of those on an element whose `transition-property` covers it, the document
starts a track from the value before (or from where a running track is) to the new one, and paint ties it to the
commands that draw the value: the box's solid background fill, its border, its opacity (its fade, or its isolated layer), and the glyph runs
and decoration lines of its text and of descendants that inherit the color. `DisplayList` carries the tracks, the
ties and the time. The GPU keeps each track as a 64-byte record after the cold records (WebGPU guarantees four
storage buffers to a shader, and those are taken), and an instance names its track in the high 16 bits of its
kind, so even a bare glyph can follow one. `Document::set_time` moves the clock with no restyle or paint, the host
hands it to `Renderer::set_time`, and that writes four bytes. While a track runs, paint keeps drawing what it ties
to, even at its transparent or fully opaque end: a box fading in from `opacity: 0` is painted and faded, and a
background going to `transparent` is still a fill. A track ends when its time is up, when the property changes
without a transition, when `transition-property` stops covering it, or when the element is no longer styled; the
element then repaints once with its style's value. Reversing a running transition to where it started shortens it
by how far it got (CSS's reversing shortening, from the eased progress), and a negative delay is shortened with it.

**Transforms.** A `transform` transition's ends are lists of at most four functions (translate, scale, rotate,
skew), with lengths resolved against the box drawn until then. Lists of the same functions in the same order (or
one list and `none`) mix function by function, so `rotate(0deg)` to `rotate(720deg)` turns twice; any others are
decomposed into translate, rotate, scale and skew and mix as those, turning the short way, as CSS's matrix
interpolation does. The track keeps the box's `transform-origin` as its pivot; paint ties it to the box's
`PushTransform`, and a box transitioning from `none` is drawn through an identity transform while it runs. The
shader doesn't evaluate it: `Renderer::set_time` works out each tied transform's matrix on the CPU, once, and
rewrites its record and those of the transforms inside it that aren't relative to it, 64 bytes each. Nothing inside
is rebuilt, so the renderer bounds what's inside a moving transform without it: a clip's bounds are those of the
clips around it (the shader still clips to its rect), a layer inside one covers its clips, and nothing is culled.
A mask, a clip path or a canvas inside has a texture drawn where it is, so paint doesn't tie that transition:
the command takes the value at the clock's time, and `Document::set_time` repaints the box at each time instead.
Hit testing takes the transition's value at the document's time.

**Keyframes.** `@keyframes` rules and the `animation` properties (`animation-name`, `-duration`,
`-timing-function`, `-delay`, `-iteration-count`, `-direction`, `-fill-mode`, `-play-state`, and the shorthand)
animate the same properties as transitions, on the same tracks. Each property an animation's
keyframes set becomes a track holding its stops: each keyframe's value, worked out as the element's style with the
keyframe's declarations applied (so `currentColor`, `em` and `var()` are the element's), and the element's own
value at a missing `0%` or `100%`. A keyframe's `animation-timing-function` eases the way to the next one. The
track's `from` and `to` are both the element's own value, drawn while the animation has no effect (in its delay
without a backwards fill, after its end without a forwards one). The GPU keeps the stops as records after the
tracks', up to 16 a property (the ones in between go past that), and the shader works out the iteration, the
direction and the segment from the time. An animation is drawn over a transition of the same property; when
several animations set one property, the last named wins. A restyle that still names an animation keeps its start;
one that finished without a fill isn't started again until its name goes away and comes back. A paused animation
is held where it was. The caret blinks this way: `sprig-caret.on` plays the user agent's `sprig-caret-blink` (half
a second shown, half hidden, forever), and the document restarts it from now each time the caret moves, so it
stays solid while you type and blinks once it's still.

Keyframes of `transform` resolve each stop's list against the element's border box from the last layout, so a
`translateX(50%)` is half the box's width; when a relayout changes the size of a box whose stops have percentages,
its track is worked out again. The stops' lists are lined up the way a transition's are: function by function when
each stop has the same kinds, in the same order (missing ones counted as identities), and as matrices otherwise,
each rotation the short way round. The renderer evaluates a transform track on the CPU, at the frame's time, as it
does a transform transition.

With the event log on, each update reports where the page's animations got to since the last
(`animation_events`, until the next update): an animation's start, each iteration after the first, its end and its cancel (its
name gone from the element's style before it ended), once an animation however many properties it animates. They
come from each track's start and length, worked out at the update's time, so an update that jumps past several
iterations reports the last; animations already playing when the log turns on aren't reported as starting, and the
user agent's own (the caret's blink) aren't reported.

Limits for now: a groove, ridge, inset or outset border changes color at once (its sides are shaded from the
color); a `currentColor` border or background doesn't follow a color transition; a background drawn on the
canvas (the root's or body's) changes at once; `linear()` easing with stops is a warning, and ignored. Instances can name up to
65535 tracks; past that, what they draw takes its end value at once.

**What can animate.** Only properties that don't change layout: `transform`, `opacity`, colors (background, border,
text, shadow), shadow offset and blur, gradient stops and `border-radius`. `transition` on any other property
(`width`, `height`, `margin`, `padding`, `gap`, `font-size`, flex values), or one not built yet, is a warning
naming what does transition, and the property changes at once.
A later layout-animation mode can cover most of those with FLIP: lay out once at the end state, then animate a
transform from the old box to the new one on the GPU. Text doesn't reflow during such an animation.

**The CPU evaluator.** Tracks are deterministic, so the CPU can compute any animated value at any time with the same
function the shader runs, without asking the GPU. It runs only on demand, never per frame:

- **Retargeting:** a transition interrupted halfway starts its new track from the value at that moment.
- **Hit testing:** the boxes under the pointer are evaluated at the event's time.
- **End events:** `transitionend` and `animationend` are timers, since a track's end time is known when it starts.
- **The CPU reference renderer:** `sprig render --time 0.3s` draws any moment of an animation, so an agent can
  check a transition frame by frame and GPU frames can be image-compared at fixed times.

**Bounds.** Culling and redraw regions use the area an element covers over the whole animation, not its current box.
Easing curves that overshoot (`cubic-bezier` with control points outside 0 to 1) widen that area; it's bounded from
the curve's control points.

## Benchmarks

"Faster than everything" is a claim to check, not a slogan. A `bench/` workspace beside the crates builds the same
UIs in Sprig, in Sprig's immediate mode, and in the libraries we compare against (Dear ImGui and egui first), so
those never become Sprig dependencies. They run on CI runners, never on a developer machine, and report CPU time per frame, GPU time per
frame, bytes uploaded and allocations:

- **Idle:** a 10,000-node dashboard with nothing changing.
- **Hover:** moving the pointer across a grid of buttons with hover styles.
- **Animating:** 1,000 elements transitioning transform, opacity and color at once.
- **Scrolling:** a 10,000-row list.
- **Long list:** a 1,000,000-row list, with rows only for what's in view.
- **Feed:** a 200-row list that gains a row at the top and loses one at the bottom every frame.
- **Live numbers:** a table of 1,000 numbers that all change every frame (immediate mode's best case).
- **Restyle:** swapping the theme's custom properties on the whole tree.
- **Resize:** a window resize that relayouts everything.
- **Startup:** from source files to the first frame on screen, held to a 33 ms budget (two frames at 60 Hz)
  rather than raced.
- **Spinners:** 100 animated loading spinners, a Lottie animation in Sprig and drawn by hand in the others.

The results go in the README once the repository is public, losses included, and a regression beyond the runners' noise fails CI.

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
best), Luau (fast, sandboxed, built for game UI) and WASM modules. Decided after G8: no embedded language for now.
Behavior is Rust (callbacks, `sprig-bind`, the immediate-mode and widget crates), the C API for engines, and the
remote-control protocol for agents.

## Immediate mode

`sprig-im` (the `im` feature of `sprig`) builds UI the way Dear ImGui does: `ui.button("Save")` every frame, with
`clicked()` on the response, and no tree for the program to keep. The widgets live in a document anyway. Each is
one of `sprig-components`' components, a plain element with an `sp-` class, copied in from a parsed template (`Document::template` and
`insert_template`) the first frame it's built, and kept while the code keeps building it. Widgets are matched
by an id made from their container, their kind and their label (or their count among their kind, or an id the
code gives); a widget built ahead of where it was is moved, one built for the first time is inserted, and one
not built is removed when its container ends. A widget changes the document only where it changed, through the
setters that compare first, so a frame that builds the same UI changes nothing and costs no layout or upload.
Input comes back through the document's event log (`set_event_log`, `events`, read with an `EventCursor`):
what was activated, edited, pressed and dragged, by node, which the context maps back to widgets. Reading takes
nothing, so the widgets and the app's own code on the same page read the same events. The theme is a stylesheet any
page can restyle, and a widget can carry the page's own classes too.

A list builds only the rows in view, with `space` for the rest, as a list clipper does. Two ids the same in
one container are reported with the line that built the second, and kept apart.

## Tool controls and flavors

Sprig's controls are meant to carry a game editor or a desktop tool, as Dear ImGui and Unreal's Slate do. Each
control is one component in `sprig-components` (markup, its named parts, and the theme's rules), and its behavior
that isn't markup (a drag field's scrubbing and parsing, a tree's arrow keys) is plain functions there too
(`DragSpec`, `tree_key`), so immediate mode and the retained widgets build the same elements and act the same.

The table compares them, control by control. "im" is `sprig-im`, "widgets" `sprig-widgets`; a dash is not built
yet. The rows marked next are the roadmap, roughly in order.

| Control | Dear ImGui | Slate | Sprig im | Sprig widgets | Next |
|---|---|---|---|---|---|
| Drag field (min, max, step, format) | `DragFloat` | `SSpinBox` | `drag`, `drag_int` with `DragSpec`: Shift ×10, Alt ×0.1, click or Enter to type, Escape cancels | `drag`, `drag_int` | |
| Vector fields, colored axes | `DragFloat3` | `SVectorInputBox` | `vec2`, `vec3`, `vec4` | `vec2`, `vec3`, `vec4` | |
| Slider | `SliderFloat` | `SSlider` | `slider` | `slider` | |
| Spin box (arrows) | `InputInt` | `SSpinBox` | — | — | next |
| Checkbox, toggle, radio group | yes | `SCheckBox` styles | `checkbox`, `toggle`, `radio` | `checkbox`, `toggle`, `radio` | |
| Combo, searchable | `Combo` (no search) | `SComboBox`, `SSearchableComboBox` | `combo` (search box past 9 items), `combo_enum`, `combo_with` | `combo`, `combo_enum`, `combo_with` | |
| Color swatch and picker (HSV, alpha, hex) | `ColorEdit4`, `ColorPicker4` | `SColorPicker` | `color`, `color3`: a chip and its hex code, opening a square of saturation and value, hue and opacity strips, the channels as drag fields and the hex code to type | `color`, `color3` | eyedropper, saved colors |
| Text input, placeholder, search box | `InputTextWithHint` | `SEditableTextBox`, `SSearchBox` | `input_text`, `search` | `field`, `search` | |
| Multiline text | `InputTextMultiline` | `SMultiLineEditableTextBox` | — | — | im and widgets on the core's `textarea` |
| Collapsing header | `CollapsingHeader` | `SExpandableArea` | `collapsing` | `collapse` | |
| Tree view (selection, keys, lazy children) | `TreeNode` | `STreeView` | `tree_view`, `tree_item`: arrows, Home, End; children built only while open | `tree_view`, `tree_item` | multi-selection |
| List box (single, multiple) | `Selectable`, `BeginMultiSelect` | `SListView` | `list_box`, `list_box_multi`: a click, Ctrl and Shift clicks, arrows, Home and End (Shift extends) | `list_box`, `list_box_multi` | virtual rows for long lists |
| Table (resizable, sortable, virtual rows) | `BeginTable` | `SListView` + `SHeaderRow` | `table`: a heading's click sorts, its edge sizes its column, a press selects a row; only the rows in view built, and a cell holds any widgets | `table` with `TableVars`, on `VirtualList`: text cells, the rows shown in the order a compare function puts them | keys through rows; widgets' cells holding widgets |
| Tabs | `BeginTabBar` | `SDockTab` | `tabs` | `tabs` | |
| Splitters | (none; tables or child windows) | `SSplitter` | `split_h`, `split_v`, `pane` | `split_h`, `split_v`, `pane` | |
| Docking | docking branch | tab manager | splits and tabs only | — | later: panels dragged between splits |
| Menu bar, menus, submenus | `BeginMenuBar`, `BeginMenu` | `FMenuBarBuilder` | `menu_bar`, `menu`, `menu_item`, `menu_check` | `menu_bar`, `menu`, `menu_item`, `menu_check` | keyboard through menus |
| Context menu | `BeginPopupContextItem` | `FMenuBuilder` | `context_menu` | `context_menu` | |
| Toolbar, icon buttons | (buttons) | `FToolBarBuilder` | `toolbar`, `tool` with `icon` (inline SVG), `tool_separator` | `toolbar`, `tool` with `icon`, `tool_separator` | |
| Status bar | (none) | status bar subsystem | `status_bar` | `status_bar` | |
| Tooltip | `SetItemTooltip` | `SToolTip` | `tooltip` (after half a second of hover) | `tooltip` | the core's `title` |
| Modal, popup | `BeginPopupModal` | modal `SWindow` | popups inside pickers and menus | — | next: modal |
| Toasts | (none) | `SNotificationList` | — | — | next |
| Progress bar | `ProgressBar` | `SProgressBar` | `progress` | `progress` | |
| Breadcrumbs | (none) | `SBreadcrumbTrail` | — | — | next |
| Property grid, inspector | (tables) | `IDetailsView` | `props`, `prop`, `prop_group`, `inspect` with the `Inspect` trait | `props`, `prop`, `prop_group` | widgets' `inspect`, reflection through `sprig-reflector` |
| Log, console | (demo code) | `SOutputLog` | `log`: only the lines in view built, keeps to the end | `log`, the same | filter by level |
| Asset browser grid | (demo code) | content browser | — | — | later |
| Curve, gradient editor | (none) | `SCurveEditor` | — | — | later |
| Keyboard focus and navigation | nav | navigation config | Tab, arrows, Enter; trees and pickers move their own focus | same | menus by keys |
| Disabled, hover, active, focus states | `BeginDisabled` | yes | theme rules for each, `:focus-visible` rings | same | |

A flavor is the look of all of them at once: a style sheet of the theme's custom properties (`--sp-bg`,
`--sp-accent`, `--sp-row`, `--sp-font-size` and the rest, set on `.sp-root`), applied after the theme, so
switching flavors is swapping one sheet (`set_flavor`) and nothing is restyled by hand. Every rule in the theme
reads its colors, type and sizes from the tokens, and a page can set any token itself. The flavors:

- **editor**: dark, dense. Neutral grays, so the viewport's own colors read true beside the panels; one blue
  accent, for selection and focus alone; 12px type and 20px rows, so an inspector shows many properties without
  scrolling; small radii; no transitions, since a tool answers at once.
- **editor-light**: the same sizes on light grays, for bright rooms, with the accent darkened to keep its
  contrast.
- **app**: light and roomy, for desktop apps people use now and then. 14px type, 32px rows (a finger can hit
  them), larger radii and a soft focus halo.
- **app-dark**: the same sizes on dark blue-grays.
- **hud**: in-game menus over a running game. No page background and translucent panels, so the game shows
  through; 16px type and 40px rows, readable from a couch; an amber accent; square corners; 3px focus rings,
  since a controller's focus must be seen from across a room; a text shadow over busy scenes.
- **base**: the theme's own tokens, the look pages had before flavors.

`sprig view editor.rs` runs an editor built from them: menus, a toolbar, a hierarchy, a viewport, an inspector,
a log and a status bar, with a flavor picker in the toolbar. `sprig view gallery.rs` shows every control, with the
same picker.

## Agent tooling

- `sprig render page.html --size 800x600 -o page.png`: a deterministic PNG from the CPU reference renderer, and
  with `--time` (M3), any moment of the page's transitions.
- `sprig check page.html`: diagnostics as text or JSON, each with a file, line, column, and what to use instead.
- `sprig dump page.html`: the node tree with computed styles and laid-out boxes, for checking layout without pixels.
- `sprig spec`: the supported subset as JSON, so an agent can look up a property before using it.
- `sprig playground`: a local page with an editor beside Sprig's drawing, drawn every frame as any UI is (a
  frame where nothing changed costs next to nothing), for people
  trying the subset by hand (its completions and hovers come from `sprig spec`, so it offers only what Sprig
  supports), with the browser's drawing of the same markup beside it to compare. The same page
  is published on GitHub Pages, drawing with `sprig-web` (built for `wasm32-unknown-unknown` with wasm-bindgen:
  one page kept between frames, drawn by the GPU renderer with WebGPU, or on the CPU where the browser has
  none; there `cpu::Renderer` keeps the last frame, its glyph and path masks and its layers, and draws again
  only where the commands an update changed were or now are), along with the conformance report.

## Milestones

| | Scope |
|---|---|
| **M0** | Headless pipeline: markup and CSS parsing with diagnostics, cascade, sprig-flow layout, display list (fills, gradients, borders, box shadows, clips, opacity layers), CPU reference renderer, text through Glyphux; `sprig render`, `check`, `dump`, `spec`. |
| **M1** | The GPU scene in wgpu: resident instance records with transform, clip and track indices, per-node uploads, analytic AA and Glyphux MSDF text, image-compared against the CPU reference. Incremental style, layout and paint from the dirty bits. A winit host with live reload. The benchmark workspace with the idle, restyle, resize and cold-start scenes. |
| **M2** | Input: hit testing, hover/active/focus, keyboard navigation, events; the script protocol and a first language. |
| **M3** | Scrolling as GPU offsets with compute culling; transitions as GPU tracks, with the CPU evaluator, transition events and `sprig render --time`; `@keyframes` and `animation` on the same tracks; text entry (single-line fields, the on-screen keyboard and IME composition came early, see Status; `textarea` came in 0.80.0). |
| **M4** | Hosts: C ABI, Godot and Unreal plugins sharing the engine's GPU device, wasm/WebGPU. Mobile hosts with their screen-density helpers: Android's measured `xdpi`/`ydpi` through JNI, iOS from a table of models, both as `ScreenDensity` (the desktop window measures it already). |
| **M5** | `<scene>`: Speedline scenes as elements. |
| **M6** | The rest of the CSS people reach for. `float` and `clear` came early (see Status); text wrapping around floats, its lines shortened beside them, came in 0.89.0 (G14). Inline boxes in lines (`inline-block`, `inline-flex`, `inline-grid`) came in 0.85.0 (G10); `vertical-align` came in 0.86.0 (G11), and inline padding, borders and margins that move text in 0.87.0 (G12). `perspective`, `perspective-origin`, `transform-style: preserve-3d` and `backface-visibility` as 4x4 matrices in the GPU's transform records, so a 3D card flip costs what a 2D move does. `filter` came in 0.73.0, as GPU passes the size of the element (blur as two separable passes, color filters as one matrix on the composite); `backdrop-filter` came in 0.74.0, a copy of the target under the element, filtered. `::before` and `::after` with `content` came in 0.88.0 (G13). Vector layers through vello: an svg or lottie element opts into being rendered by vello into a texture of its own, composited into the scene as an image instance, for drawings too large or too animated for the path atlas, with the page's own path renderer staying the default. |

### First: one core, equal front ends

Before more milestones: markup, immediate mode, retained widgets and any front end someone writes next (a
TSX-like language, an engine's own) should be equals over one typed core, not guests of the HTML parser. Today
the core is typed from computed style down (`Decl`, `ComputedStyle`, sprig-flow, the display list, sprig-render),
but the tree tells elements apart by tag name, and the only public way to build is markup, so im and the widgets
reach the core through text. The work below comes first, in this order, with every perf problem met along the way
fixed as it's found.

| | Work |
|---|---|
| **S1** | Done in 0.65.5. `Document::create_element` and `create_text`: building nodes without markup, from the creators the document already has inside. The widgets' text and block anchors, and im's, move onto them. |
| **S2** | Done in 0.66.1, as `set_offset` and `Translate`. A paint-only `set_transform` that takes percentages, beside `set_translate`: sliders and progress bars stop writing `style="transform: ..."` text that's parsed again at each restyle. |
| **S3** | Class handles (`ClassId`): classes switched on and off by id, the `class` attribute's text made only when something reads it. |
| **S4** | Done in 0.72.0: the canvas color is the root pass's first instance, and `set_backdrop` is the option. See-through by default, in sprig-wgpu and the CPU renderer: where the page paints nothing (no `html` or `body` background), what's under it shows, with no clear to an opaque color and no white backing, so Sprig draws last, over an engine's frame, as it is. Clearing to a color first is an option a host turns on. |
| **E1** | Done in 0.66.0. Events every front end can read: im and the widgets each drain the one event log today, so on one page the first takes the second's clicks. Each frame's events stay readable by all of them. |
| **P1** | Done in 0.65.5. Restyle roots kept in a set, not found by a linear search (`restyle_from`), which is quadratic in the widgets changed in one frame. |
| **M1** | An element kind (`Kind`) set when it's made: the forty-odd tag-name lookups in the core become kind checks and kind-indexed sets. The tag stays as the selector name; Sprig's own primitives become new kinds, not made-up tags. |
| **M2** | Style handles: typed `Decl` blocks applied at inline precedence, so a style set from Rust is parsed once, or never. |
| **M3** | Typed `set_points` (plots) and `set_effect_input` (effect parameters), instead of numbers formatted to text. |
| **M4** | Components as typed specs with named parts, not child-index paths; im takes a component set as the widgets do. |
| **M5** | Done in 0.70.0, with G2. The C API builds trees and reads events: create, move, remove, templates, the event log. |
| **M6** | `css!` builds its rules as it compiles, rather than handing over text that's parsed again at run time. |
| **L1** | The markup parser in a crate of its own (`sprig-markup`), `Document::from_html` behind a default `markup` feature, and a guide to writing a front end (`docs/frontends.md`) with a small one as its example. |
| **L2** | Host content as a kind: a natural size, input in its own coordinates. Backend textures as images are available through the C API, wgpu and Lumina in 0.96.0; see G21. |
| **L3** | A root element, rather than assuming `html` and `body`. |

The README and this document then lead with the core and its front ends, CSS conventions styling all of them,
rather than with HTML.

Handles stay safe across threads. A `Document` runs on a thread of its own (the window's page thread) and its
frames reach the renderer as `FrameDelta`s, so:

- Handles (`ClassId`, style handles, kinds) are plain `Copy` indices into tables the document owns: no `Rc`, no
  `RefCell`, no global interner behind a lock on a hot path. A handle means something only to the document that
  made it, and is checked where it's used (a stale or foreign one is refused, never undefined).
- `Document` stays `Send`, asserted at compile time; front ends that keep `Rc` state (im, the widgets) live on
  the document's thread, as they do now.
- What the renderer sees doesn't change: handles resolve to computed styles and display-list commands before a
  `FrameDelta` is recorded, so the render thread and foreign backends never see a handle.
- Incremental paths still match fresh frames, with a test for each new one.

### Then: what game UI expects

Compared with game UI libraries that take HTML and CSS too (RmlUi most of all), Sprig's renderer, text, animation
and speed are ahead, and these are the holes. Each is its own release, in this order, with a perf pass after
each.

| | Work |
|---|---|
| **G1** | Done in 0.69.0. Positioning as CSS does it: an absolute box against its nearest positioned ancestor, `position: fixed` against the viewport, `z-index` with stacking contexts. |
| **G2** | Done in 0.70.0. The C API catches up: build, walk and remove trees, templates, the event log and animation events, fonts from memory, IME composition, the field being typed into, the mouse cursor. Node handles are generational, so a removed node's handle names nothing. Engine textures sampled as images follow in 0.96.0 (G21); canvas slots remain available for direct host drawing. |
| **G3** | Done in 0.72.1. A paint shader any engine can use: the WGSL as Slang/HLSL from the C API, kept equal to it by a test, a binding-agnostic core, and the contract fixes the Lumina port found ([engines.md](engines.md)). The shader and the contract's wording are done in 0.71.0: naga translates the math to HLSL, and an engine writes only its bindings. Key names, wheel lines, density from a native window and the canvas' target came in 0.71.1, see-through by default (S4) in 0.72.0, and a C example that draws canvases, flat and rounded, in 0.72.1. |
| **G4** | `filter` and `backdrop-filter` as passes the size of the element (see M6). Done: `filter` in 0.73.0 (see Filters): a blur is two passes, color functions one matrix on the composite, and a drop shadow one pass more. `backdrop-filter` in 0.74.0, a copy of all that's in the target under the element, filtered. |
| **G5** | Done in 0.75.0. Game art: `border-image` nine-slice (every repeat mode, `fill`, widths and outsets), sprite-sheet regions as images (`#xywh=` media fragments on any image address), image tinting (`image-tint`). An image command draws a region of its image, so a sprite is never copied out of its sheet. Since 0.92 a border image's pieces meet without seams: a side one piece shares with another gives each pixel there wholly to the piece its center is in, and only the frame's outer sides are antialiased. |
| **G6** | Form controls: checkbox, radio, range, `select`, `textarea`. Checkbox, radio and range are done in 0.77.0: `input` types with anonymous boxes the UA sheet draws, `:checked`, groups by `name` and `form`, labels, keys, pointer and touch dragging, and the C API. `select` is done in 0.78.0: options and groups, a list fixed under it (made while it's open), `:open`, keys, and the C API. List boxes came in 0.90.0: a `multiple` select, or one with a `size` over 1, keeps a `sprig-list` of its options (made again when they change), `size` rows tall; Ctrl and Shift with clicks and arrows, Space, Ctrl+A, live reload of all it chose, and the C API. `textarea` is done in 0.80.0: wrapped lines in a scroll container, carets and selections over lines, Enter, Up and Down, and a starting value from its text. |
| **G7** | Data binding in markup, and a localization hook for text. Done in 0.81.0: `sprig_bind::Model` names values, records, lists and a translator; `Model::bind` reads `{{expr}}` in text and `data-if`, `data-class-*`, `data-attr-*`, `data-value` and `data-checked` (both ways for a bare name), `data-t` and `data-for` (one level; copies made and taken away at the list's end), with a small expression language (arithmetic, comparisons, `?:`, `t()`, `fixed()`, `round()`). Errors are reported per node, and the rest binds. |
| **G8** | MSDF text for big and scaled text, and live reload that keeps scroll, focus and what's been typed. Live reload is done in 0.82.0: `Document::keep_state_from` matches elements by `id`, or by their place under the nearest element with one, and carries scroll offsets, each user's focus, the selection, and controls' values and checks (unless the new markup changed them); `sprig view` and `sprig_document_keep_state_from` use it. MSDF text is done in 0.83.0, which completes G8: glyph runs at 48 device pixels and up (font size times the transform's scale, unblurred) draw from one multi-channel distance field per glyph (64 texels per em, a range of 8), kept in the image atlas; overlapping strokes are merged first, so crossings leave no specks. The CPU reference and the GPU sample it alike. Not yet: choosing by an animated scale's largest value. |
| **G9** | Done in 0.84.0. Word breaking: `overflow-wrap` and `word-break`, inherited as in CSS, set on Glyphux's `ParagraphStyle::break_words` (Glyphux 0.8.0). By default a word too wide for its line overflows it, as CSS has it; `break-word` breaks it where it overflows, `break-all` breaks anywhere to fill each line, and with `anywhere`, `break-all` and `word-break: break-word` the min-content width is the widest cluster, not the widest word. A `textarea` breaks words, as browsers' do. |
| **G10** | Done in 0.85.0. Inline boxes: `inline-block`, `inline-flex` and `inline-grid` sitting in a line of text, on its baseline. Glyphux 0.9.0 lays out a placeholder (`Span::inline_box`) that lines break around as they do a glyph, and that makes its line as tall as it reaches. In Sprig the boxes are children of their text's leaf: they're sized first (shrink to fit, unless they have a width), the text is laid out with a placeholder for each, and each box goes where its placeholder is. An inline-block sits on its last line of text's baseline, however deep the line is, an inline-flex or inline-grid on its first item's (that item's bottom edge if it has no text), and one with no text, or that clips, on its bottom margin edge. `vertical-align` followed in 0.86.0 (G11). |
| **G11** | Done in 0.86.0. `vertical-align` on inline text and inline boxes: `sub`, `super`, lengths and percentages (of the element's line height) raise or lower it, adding up when nested; `middle` centers it on the parent's middle (its baseline plus half an x-height, taken as 0.5em); `text-top` and `text-bottom` line its top or bottom up with the parent font's; `top` and `bottom` put it at its line's top or bottom, the line growing to fit. Glyphux 0.10.0 lays this out (`Span::vertical_align`: a raise, or the line's top or bottom), and a raised piece makes its line as tall as it reaches. `sub` and `sup` elements are smaller and lowered or raised. A raised element's background, borders and decorations stay where they'd be unraised, on the line's baseline. |
| **G12** | Done in 0.87.0. An inline element's margin, border and padding at its start and end take room in its line: the text after them moves, and lines break as if they were glyphs. Glyphux 0.11.0 lays them out (`Span::edges`: pixels before a span's first byte and after its last, swapped in right-to-left runs); Sprig adds up the edges of the elements each run starts and ends, cutting runs where an element starts or ends. Broken over lines, an element is sliced, as `box-decoration-break: slice` has it: its start edge, border and rounded corners only where it starts, its end's only where it ends. Percentages are of nothing, as the text is built before its width is known. |
| **G13** | Done in 0.88.0. `::before` and `::after` (and the old one-colon `:before` and `:after`) end a selector and count as a type; `content` takes `normal`, `none`, strings and `attr()`. Their rules join the element's matched set, so its style holds their computed styles (`ComputedStyle::generated`), inherited from it, and a change to them is a change to it. The document makes each a node of its own, an element tagged `::before` or `::after` with the text in it: its parent is the element, but it's in none of the element's lists of children (`Tree::generated`), so the document's structure, selectors and the C API never see it, while layout reads `Tree::rendered` and lays it out like any child. One made or taken away is a splice; one restyled or retexted changes in place. A pointer over one is over its element. They don't transition or animate yet (a warning says so); quotes and counters aren't in. |
| **G14** | Done in 0.89.0. Text wraps around floats. sprig-flow's `BlockContext::float_bands` gives the stretches of a box's content that floats narrow; a text leaf laid out in a block formatting context with floats in it takes them as Glyphux `Band`s, and Glyphux 0.12.0 breaks each line at the room the bands leave where it sits (found by the paragraph's strut), moves a line too narrow for its first word down past them, and aligns each line in its own room (`LaidLine::inset`). Anonymous text is block-level to block layout, so it joins its container's formatting context. A leaf beside floats is measured and laid out afresh, past its caches, as blocks beside floats already were. |

### Next: the holes left

G1 to G14 closed the gaps that game UI hits first. What's left, in this order, each its own release with a perf
pass after it:

| | Work |
|---|---|
| **G15** | Done in 0.95.0. Glyphux 0.13.0 uses the requested line height even below the font's ascent plus descent. Negative half-leading places the baseline as CSS specifies, including zero-height lines. Ink bounds and incremental damage follow glyphs beyond their line boxes; CPU and GPU regression tests cover the overflow. |
| **G16** | Done in 0.97.0. Every supported property accepts `inherit`, `initial`, `unset`, and `revert` as `unset`. Shorthands expand in cascade order, custom properties reset or inherit, and explicit inheritance preserves computed lengths through font changes and viewport resizes. Keywords work in inline styles, SVG presentation attributes, generated content and keyframes too. |
| **G17** | Done in 0.98.0. `:not()`, `:is()` and `:where()` accept nested compound selector lists with CSS specificity, forgiving `:is()`/`:where()` lists and diagnostics for discarded branches. Indexing and incremental invalidation include nested tests. Sibling combinators stay out, on purpose (see Selectors). |
| **G18** | Animation breadth: `box-shadow`, `border-radius`, `filter`, gradient stops and `text-shadow` transition and animate, as GPU tracks where the record holds them; `::before` and `::after` transition and animate as elements do. Layout properties stay out: FLIP is the plan for those. |
| **G19** | 3D transforms (see M6): `perspective`, `perspective-origin`, `transform-style: preserve-3d` and `backface-visibility`, as 4x4 matrices in the transform records, so a card flip costs what a 2D move does. |
| **G20** | Game text: `-webkit-text-stroke` outlines (from the distance field where the text is MSDF, a widened coverage otherwise), and `nav-up`, `nav-down`, `nav-left` and `nav-right` to fix a d-pad route where distance-based focus picks wrongly. |
| **G21** | Engine textures pulled forward in 0.96.0 (L2): image addresses name opaque host texture keys through the C API, with direct sampling by wgpu and Lumina, optional CPU references, sprite fragments, tint, backgrounds and nine-slice borders. Typed host effect inputs also bypass CSS string updates. The reference D3D12 backend and texture hooks in the Godot/Unreal adapters remain. |

Smaller ones, taken alongside: edges that meet where no border hides what's under them (two boxes side by side
on a turned card, a see-through fill against a border), where each shape's own coverage lets what's under them
show through between (an opaque child against its parent's solid border has the border's color laid under its
edges since 0.91); a `filter` reaching past the target's edge, which the CPU reference
reads as transparent and the GPU as what's drawn there; a background, border or shadow that appears (on `:hover`, most often) patched
into the list as a splice, where today a command added outside a scroll container builds the whole list again;
`pre`, and `q` with quotes; typing a name to jump to an option, and dragging to choose a run, in list boxes
and drop-downs; quotes and counters in `content`; choosing MSDF text by an animated scale's largest value.
Accessibility (a tree for screen readers) and mobile and console hosts (M4) come after G21.

Scripting: no embedded language for now (see Scripting); Rust is the way to script a page.

## Status

M0 works end to end: `sprig render examples/dashboard.html` draws the page through every stage. Where it differs
from a browser today:

- **Paint order is CSS's, read out with layout.** Paint and hit testing walk one tree of boxes, built as layout
  is read out: an out-of-flow box sits under its containing block (so a box between them doesn't clip or scroll
  it), and a box with a `z-index` goes up to its stacking context, drawn there by `z-index` around the in-flow
  boxes. Where it differs from a browser: a positioned box without a `z-index` is drawn over its in-flow siblings
  but not lifted further, so it can't reach over the later siblings of a static box it's in; a box with a
  `z-index` stops at a box that clips it, rather than drawing over that box's later siblings, clipped; and an
  offset set from code (`set_offset`) moves a box without making it a stacking context.
- **Paint is incremental while the page keeps its shape.** Changes restyle only the subtrees they can reach, and
  layout updates its kept tree in place (a new `display`, or text appearing where there was only whitespace,
  builds the tree again). Paint then compares the new layout with the old: when the same boxes and texts are
  there and fewer than half of them moved, it repaints just the restyled and moved ones in place, and the GPU
  rewrites just their instances (each glyph run has a quarter more instances than it drew, and once it has
  changed, half as many again, so text can grow a little in place). A box with two or more children that doesn't clip, scroll, transform or mask is a group: it
  draws its background, border and contents in its own coordinates, through a translation to the whole pixel at
  its corner, so a group that moves (cards a resize reflows, rows pushed down) has only that translation
  rewritten, and what's inside it doesn't count as moved. A box gaining a shadow or a layer, a clip that moved, or what's inside a layer moving past
  the layer's texture rebuilds the list and uploads all of it. Children added to a scroll container or taken out
  of it (a feed's new rows, old ones dropped) don't rebuild it either: paint cuts out the commands of the rows that
  left the window, builds just the rows that came into it and splices them in where they go, and patches the rest
  that moved, though the GPU still uploads the whole list for now. Plain text that changes in place (live numbers, a
  clock) takes a lane of its own: when only text nodes changed, each plain, in one style, on one line and still
  within the size its layout allowed for it, layout shapes the new text into its paragraph without touching the
  boxes around it, and paint writes the new glyphs straight into its command. An absolutely positioned box whose width and height are each set, or
  fixed by both insets, is a relayout boundary: a change inside it lays it out alone, with what it was last laid
  out with, and the boxes holding it keep what they measured, unless it comes out a different size after all. Reloading a file restyles and lays out the whole page.
- **Elements are added, moved and removed from Rust** with `insert_html`, `insert_clone`, `move_node` and
  `remove`, each checking its nodes and returning an `EditError` it refuses for. Markup inserted this way reports
  its parse errors like a page's, and a `<style>` in it is reported and left out (style sheets are the page's).
  Removing an element lets go of the hover, press and focus inside it, its fields and keyboards, and its scroll
  offsets; moving one keeps them, and turns its old ancestors' `:hover`, `:active` and `:focus-within` off and
  its new ones' on. The next update takes edits in place: it styles only what was added or moved (and the
  elements it went into, when a selector such as `:first-child` tests a child's place among its siblings), and
  splices it into the kept layout tree, whose boxes are reused for everything else, so sprig-flow measures only
  what changed and the boxes holding it. Removed boxes are left in the tree's arena until they're half of it, and
  then the tree is built again. A parent with inline content (text, or inline elements in a block) that gains or
  loses children builds the tree again, as do edits inside a replaced element. Paint draws the list again,
  moving the glyph runs it already had.
- **Hover, active and focus work in `sprig view`**, from M2's hit testing and keyboard navigation: the pointer sets
  `:hover` on the element under it and its ancestors, and the left button `:active`. A document tells up to eight
  users apart (players sharing a screen, each with a cursor and a controller): each has their own pointer, press
  and focus, kept per element as a bit per user, so an element is `:hover` until every pointer over it has left,
  two users can focus one element, and one user's keys never move another's focus. `:hover-by(n)` and the other
  `-by(n)` forms style one user's state (a character portrait ringed in each hovering player's color). Buttons,
  links with an `href`, text fields and anything with a `tabindex` can take a focus, unless disabled or not
  rendered. Tab follows HTML's order (positive `tabindex`es first, then document order) and wraps; the arrow
  keys move the focus to the nearest focusable element that way, counting distance across twice so what's in
  line wins, as a gamepad's d-pad does; a click focuses the nearest focusable element under it. Moving the focus
  scrolls each scroll container it's in as little as shows it. `:focus-visible` matches focus from the keyboard
  (or a script after it), not the pointer, and the user-agent sheet rings focused buttons and links with it.
  Enter activates the focused button or link, Space a button when it's let go (`:active` while it's down), and
  the host is told which (`KeyOutcome::Activated`): until the script protocol, what activation does is the
  host's. A focused element that stops being rendered keeps the focus until it moves.
- **Transitions run from the clock alone** (see Animation): `color`, `background-color`, `border-color` and
  `opacity` on the GPU, and `transform` as the transform records the renderer rewrites, with every easing but
  `linear()`. `examples/menu.html` fades its buttons'
  colors in `sprig view`.
- **Text entry came early from M3, one line at a time.** An `input` holds an anonymous `sprig-text` block with
  its value (or placeholder, matching `:placeholder-shown`, or a dot per character for `type="password"`), set
  through the plain-text lane. Each user who edits it gets a `sprig-caret` and a `sprig-selection` inside it
  (with `data-user`, colored per user by the user-agent sheet), made the first time and then only shown,
  hidden and moved: once a frame is laid out, the carets of fields being edited are placed from the glyph
  positions by `set_translate`, and the text scrolls the same way to keep the caret in view, in a second pass
  that has nothing to restyle or lay out, so live frames still equal fresh ones. Selections are byte ranges
  kept per user; an edit by one shifts the others' as text editors that share a buffer do. A user's keyboard is
  the host's (typing through `Document::insert_text`; Enter is `KeyOutcome::Submitted`) or Sprig's on-screen
  keyboard (`KeyboardMode::OnScreen`): rows of `sprig-key` elements in a `sprig-keyboard` opened below the field
  for that user alone, keeping their focus among its keys and other users out of it, so local players type at
  once without the console's keyboard pausing all input. `sprig view --on-screen-keyboard` uses it. An input
  method's composition is kept per field beside the value: shown spliced into the field's text, underlined by a
  `sprig-preedit` element, with the composing user's caret at its cursor; it ends when it's committed, taken
  back, or the user edits or moves their caret, and another user's edit before it moves it along. A `textarea`
  is a field over several lines: its value wraps in its text box (`pre-wrap`) and the textarea is the scroll
  container, scrolled to the caret only when a caret moves, so a wheel's scroll stays. Still to come: caret
  steps by grapheme rather than character, breaking words too long for a line, and the input types beyond text
  (which `TextInput::kind` already tells a system keyboard).
- **All input goes through `Document::input`** (see [`input.md`](input.md)): pointers of every kind, with the
  gestures a touch screen makes (taps, drags with a slop, flings with exponential decay, two-finger pans and
  pinches, `touch-action` intersected up to the nearest scroll container as browsers do), keys named as
  `KeyboardEvent` names them (shortcuts by the letter's place on non-Latin layouts, AltGr typing, word moves),
  text and compositions, the clipboard through the host, and gamepads by the W3C standard mapping (a held
  direction repeats after 0.4 s every 0.1 s, the left stick turns on at 0.5 and off at 0.3, the right stick
  scrolls). Each answers with a `Response`: whether the page took it, the outcome, what scrolled past the page
  and a pinch, so a game passes on what the UI didn't use. Flings and a held direction run from `set_time`.
- **Text on the page is selectable where `user-select` says.** The user-agent sheet makes the page `none` and
  its text blocks (`p`, headings, `li`, `label`) `text`, as an app wants. Each user's selection keeps its ends as
  the element a text flows in, which of its texts, and a byte offset, so it survives layout. Paint draws each
  selected run of a line as a fill under its glyphs, covering only glyphs whose element is selectable. A text
  with highlights is always drawn again, never moved or recolored in place; a changed selection redraws only
  the texts whose highlights changed.
- **Inline elements are text runs.** `span`, `b`, `code` and the rest color and restyle their text and paint their
  backgrounds and borders line by line, their padding, borders and margins making room before and after
  their text (percentages of them resolve to nothing). `display:
  inline` on anything else makes it block-level, as positioning or floating an inline element does. An
  `inline-block`, `inline-flex` or `inline-grid` is a box in the line, on its baseline unless `vertical-align`
  moves it. Raised text's background, borders and decorations stay on the line's baseline, not its own.
- **`::before` and `::after` are styled with their element**, so they don't transition or animate, and their
  `content` is strings and `attr()` only (no quotes, counters or images).
- **Absolute positioning is relative to the parent box**, not the nearest positioned ancestor (the layout's model).
- **No `<body>`, no body margin.** A fragment without `<html>` and `<body>` is laid out as written, so the UA's
  `body { margin: 8px }` doesn't apply to it.
- **Glyphs are rasterized on the CPU**, by the reference renderer's rasterizer, with no hinting or gamma
  adjustment, so small text is a little lighter than a browser's. The GPU renderer draws the same masks from an
  atlas, so the two agree; Glyphux MSDF glyphs, for large and transformed text, aren't in yet.
- **A paragraph's text starts on a whole device pixel.** Its glyphs keep their spacing to a quarter pixel from
  there, but the paragraph's origin snaps to the nearest pixel, so text that moves (a resize, an animated
  offset) moves by whole pixels and doesn't shimmer. When the page is painted again in full, a text whose
  paragraph and alignment didn't change moves its glyph runs from the last display list instead of reading its
  glyphs again, and the GPU moves their instances without looking up its glyphs again. SVG and Lottie text is placed to a quarter pixel from the page's
  origin instead, so it animates smoothly.
- **`text-transform` maps each character on its own**, as Unicode's case mappings have it, with no language
  rules (Turkish dotted i, Dutch ij) and upper case where `capitalize` would use title case. A word for
  `capitalize` starts after whitespace, and its first letter is the first one before any letter or digit.
- **Decoration styles are drawn from the solid line's place and thickness:** `double` is two such lines a
  thickness apart, centered where the solid one is; `dotted` is square dots one thickness wide and `dashed` is
  dashes three thicknesses long, each a repeating gradient started on a whole pixel; `wavy` is a stroked path
  one thickness wide, half waves two thicknesses long and high.
- **`letter-spacing` goes after each cluster,** so a ligature or a letter with its marks takes it once, and
  ligatures aren't turned off for it as CSS asks. It goes after a line's last character too, inside the line's
  width (trailing spaces hang with theirs), as browsers draw it. A percentage is of the font size, as in CSS
  Text 4. The `…` of `text-overflow: ellipsis` isn't spaced.
- **Decoration lines are placed by the text's first decorated run:** its font's underline position
  and thickness, at its size, for every run of the text (a browser uses the font of the element that declared
  the line). A line-through sits a third of the ascent above the baseline, since the font's strikeout position
  isn't read, and each line snaps to whole pixels. Svg text doesn't draw decoration lines; declaring one on an
  svg element is a warning.
- **An outline is drawn just after its element's descendants**, outside any clip of its own, rather than last
  in its stacking context, so a later sibling can cover it. Its corners follow the border box's. An inline
  element's outline rings each line fragment, over its text, rather than their union. `auto` is solid in the
  current color, and `invert` is a warning.
- **`text-overflow: ellipsis` cuts each line at the container's content edge**, keeping the glyphs that fit
  with `…` after them, in the font, size and style of the glyph that crossed the edge (a browser uses the
  container's), and only at the end of left-to-right lines. Inline backgrounds and borders still reach past the
  cut to the clip. A string value is a warning.
- **A background layer is drawn in its tile** in the shader, which brings each pixel into the first tile on an
  axis that repeats and leaves it clear past the tile on one that doesn't, so a grid of any size is one item.
  A gradient has no size of its own, so `auto`, `cover` and `contain` are the padding box's. A layer whose tile
  is the padding box isn't tiled: its gradient reaches on into the border, where a browser repeats it.
  `background-repeat: space` and positions from an edge (`right 10px bottom 5px`) are warnings: use `round`,
  and `calc(100% - 10px)`.
- **A repeating gradient finer than half a pixel is one color**, its stops' average, as CSS allows (stripes
  that fine would only shimmer); a conic one's stops are never merged, though near its center they're as fine.
- **A conic gradient is an angle per pixel** in the shader, clockwise from up, so a cooldown sweep or a pie of
  any size is one item. Its stops' angles are kept as percentages of a turn, and its seam and hard stops are
  sharp, not smoothed.
- **3D border styles shade a third darker or lighter.** `inset` and `outset` darken one pair of sides and
  lighten the other; `groove` and `ridge` draw two halves shaded opposite ways; `double` draws two lines a
  third of the width each. Browsers each pick their own shades; Sprig leaves near-black sides undarkened and
  near-white ones unlightened, and lightens black to a dark gray so a bevel still shows. The sides meet on the
  diagonal as solid borders do.
- **Dotted borders are round dots a border width across,** half a width in from the outer edge, one at each
  end of a side and a whole number of steps of about two widths between, so the corners have dots and the
  sides meet on the diagonal. Dots are placed along the straight side, so a rounded corner clips its dot.
- **Text shadows shadow the glyphs only**, not decoration lines, and a text's shadows all go under all of its
  text in one block of text, run by run, rather than under each element's text. Svg text doesn't draw them;
  declaring one on an svg element is a warning.
- **A canvas is a block, 300 by 150 pixels unless styled,** and has no `width` and `height` attributes: size it
  with CSS. Like an `img`, `svg` or `lottie`, it joins its line of text only when styled `display: inline`; a
  browser makes them inline by default.
- **A canvas under a transform that turns or stretches it fills its box's bounds** there, unrotated; the host
  draws into a rectangle. A transformed glyph is filtered from its upright mask, so large scales look soft.
  Changing a transform with a clip, layer or canvas inside it uploads everything again.
- **An svg is a block too,** not inline. A focal point outside a radial gradient's circle is pulled just
  inside it, as SVG 1.1 does (SVG 2 draws a cone), and `fr` isn't read. A clip path's `clip-path` of its own,
  and a use inside a `clipPath` that names anything but a shape, are ignored; a `clip-path` basic shape's
  reference box is the border box on a box and the bounds on an svg shape (no `margin-box` or
  `fill-box` keywords). A mask is one layer: no `mask-mode`, `mask-repeat`, `mask-position`, `mask-size`,
  `mask-composite` or image files, and a gradient `mask-image` covers the border box. Svg text takes the first
  of a list of `x`, `y`, `dx` or `dy` (not one per character) and leaves out `textPath`, `textLength`, `rotate`,
  decorations and vertical writing; `middle` and `hanging` baselines are estimates (a quarter of
  an em, and 80% of the ascent). Not yet: patterns, markers, and a clip larger than the atlas, which is cut off.
- **Lottie leaves out** mask expansion and feathering, track matte modes past alpha and luma, effects, image and text layers, expressions, 3D (drawn flat), round corners, merge paths, repeaters, offset,
  pucker, twist and zig-zag, and rounded star points; each is reported once per file. Every animation plays from
  the document's clock at 0, without per-element play, pause or speed yet.
- **Floats came early from M6,** in sprig-flow from taffy's float layout: `float: left | right` and `clear`
  place floats, move cleared blocks below them, and fit blocks that are formatting contexts of their own
  (`flow-root`, `overflow` other than `visible`, `contain: layout` or `paint`) beside them. A floated element is
  block-level, and paints after the in-flow boxes beside it, in the box holding it. Text wraps around floats
  since 0.89.0 (G14): each line beside one is set in the room it leaves, aligned there, and a line too narrow
  for its first word moves down past it. Not yet: `inline-start` and `inline-end`, floats inside inline
  elements, which are laid out with the inline's text and reported, and text around inline boxes beside a
  float, which is set across the whole width.
  While a page has floats, a block in another's formatting context is laid out afresh each time it's asked
  rather than from its cache, which doesn't know the floats placed before it.
- **Scroll containers came early from M3,** culled by chunks on the CPU. An `overflow: scroll` or `auto` box draws
  its content through a transform of its own, so scrolling rewrites that one transform on the GPU and uploads
  nothing else; `sprig view` scrolls the innermost one under the pointer with the wheel, and the page when none can
  move. Of its children, only those whose drawing (with shadows and outlines; anywhere, when transformed) reaches
  its window are drawn: from the start of the chunk the offset is in to a scrollport past its end, a chunk being
  32 pixels, so crossing into one draws a row or two of a list, spread over the frames. Scrolling into another chunk changes the list only when some child
  comes into the window or leaves it, so a virtual list never does: then the window slides along
  (`sprig_paint::slide`), the commands of the children that left are cut from the list and only those that came are
  drawn into it where they go, unless one that came holds a scroll container that clips, which builds the list
  again. The update says so (`Damage::Splice`: what was cut, what was added, what changed in place) and the
  renderer splices the same: the instances of what was cut come out of the draw order, what came is built after
  everything else and drawn beside its neighbors, and only what was appended is uploaded, so crossing a chunk costs
  as much as the children that moved, not the list. What splices leave behind is compacted by a full build once
  it outgrows what's drawn (or 4096 instances); a child that came holding anything but draws and its own
  transforms (a clip, a layer, a canvas) is built whole. A change that moves a child in or out draws it too; a change to a child that stays out isn't drawn (GPU
  compute culling, M3's, is still to come).
  Content that shrinks scrolls back with it at the next layout. `overflow: auto` always scrolls, and a clip, layer
  or canvas inside a scroll container makes scrolling it upload everything again.
- **Scrollbars overlay the content,** as on phones, rather than taking room from it as desktop browsers' classic
  ones do: a box's layout never depends on whether it overflows, so content that grows past it doesn't lay it out
  again. Each axis that scrolls and has somewhere to go draws a thumb, 8 px in a 12 px lane (`scrollbar-width:
  thin` makes it 4 px in 8, `none` hides it), as long as the view is of the whole and at least 24 px; its
  `scrollbar-color` gives the thumb and a track, drawn only when it shows. They are fills after the content,
  inside the clip, so scrolling rewrites them with the one transform, and a range that changes rewrites them in
  place. Every scroll container's range is kept for them (in place, from what changed), not just scrolled ones.
  A mouse or pen drags a thumb and pages by 87.5% of the view on the lane. `scrollbar-gutter` and the
  `::-webkit-scrollbar` pseudo-elements aren't supported. A visible axis beside one that scrolls scrolls too, as
  CSS computes it.
- **Long lists are virtual lists.** `VirtualList` keeps as many copies of a scroll container's one element child,
  the row template, as fit in view, plus one, each placed by a host translate (`Document::set_translate`) inside
  a block as tall as the whole list, which is their containing block. A row that scrolls out of one end moves to
  the other and is bound to the item that came into view, so a scroll that crosses one row moves one row, which
  restyles nothing, and sets its text, however long the list. Items inserted or removed move the rows that show
  the items after them, and items inserted or removed above the view turn which row shows which item, so the rows
  in view keep theirs: a feed's new item at the top moves every row down and binds one. Making the rows, and adding more when the view grows taller, adds nodes, taken in as structure edits
  are. Rows are all the template's height (variable heights
  aren't supported), and each row has that height set on it, so it's a relayout boundary: binding a row lays
  out that row alone. Offsets are `f32`, so rows past about 16 million pixels down land to the nearest pixel or two.

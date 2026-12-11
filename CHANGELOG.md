# Changelog

## 0.98.0 — Logical selectors

- `:not()`, `:is()` and `:where()` take compound selector lists, including nested functions, attributes,
  structural tests and per-user interaction states. `:is()` and `:not()` use the most specific argument;
  `:where()` adds no specificity.
- Forgiving `:is()` and `:where()` lists keep valid branches and report discarded ones. `:not()` rejects
  an invalid argument list. Combinators and pseudo-elements remain outside these functions.
- Nested class, ID, attribute and state changes restyle the right descendants. Structural edits and generated
  content match fresh frames; positive alternatives stay indexed by class, ID or type. Compounds containing
  two different IDs correctly match nothing.

## 0.97.0 — CSS-wide keywords

- Every supported CSS property accepts `inherit`, `initial` and `unset`, including shorthands, inline styles,
  SVG presentation attributes and keyframes. `revert` is an explicit alias for `unset` in Sprig's subset.
- Explicit inheritance copies computed values: parent-relative lengths remain stable with a different child
  font size, while percentages keep their basis. Inherited viewport lengths update on resize.
- Custom properties can inherit or reset; resetting to `initial` enables `var()` fallbacks. The property
  specification and playground completions include the keywords. Live repaint and resize tests match fresh frames.
- Correct the C ABI version to 4 for the enlarged pass item introduced in 0.96.0; the previous release
  mistakenly retained version 3. Hosts must rebuild against the new header.

## 0.96.0 — Typed effect inputs and engine textures

- Rust and C hosts can set per-element numeric, pixel-length and color effect inputs directly, without CSS
  parsing or layout. Overrides take precedence over CSS transitions, can be cleared, and survive compatible
  live reloads. Invalid writes leave the input unchanged; repeated writes do no work.
- Engine textures can be named by image addresses and used by markup images, backgrounds, sprites and
  nine-slice borders. The shared render core emits texture-bound image draws; wgpu and Lumina sample the host
  texture directly. Texture contents can change without a document update, atlas copy or GPU readback.
- **C ABI change:** `SprigPassItem` grows from 24 to 32 bytes with a 64-bit texture key and gains
  `SPRIG_ITEM_IMAGE`. Recompile backends against the generated header and implement the new draw item before
  registering external images. Godot and Unreal do not expose external texture registration yet.
- Lumina demonstrates an animated engine render target in a rounded markup image, alongside typed custom
  effect inputs. GPU/CPU tests cover live texture updates, references, clipping, tint, repeats and nine-slice
  composition. The existing C examples now compile and run in C99 and C23 modes in CI, with C++11 checks too.

## 0.95.0 — CSS line heights

- Glyphux 0.13.0 lets explicit line heights be smaller than the font's ascent and descent, including zero.
  Negative half-leading places the baseline as CSS specifies, so compact rows and columns no longer drift.
- Regression tests cover ASCII, shaped text, wrapping, multiple lines and ink outside the line box. CPU
  incremental repaint and GPU rendering retain that ink; all 6490 browser-layout cases still pass.

## 0.94.0 — Immediate UI and custom effects from C

- C and C++ hosts can build immediate-mode UI beside retained markup in the same document. The API includes
  text and numeric fields, menus, trees, layouts, virtualized tables and logs, stable widget IDs, scoped callbacks
  and growable UTF-8 strings. Markup gains live value editing, attribute/text reads, themes, scrolling and hit tests.
- Custom effects can be registered through C with typed CSS inputs, reach and paint callbacks, and explicit host
  data lifetime. Shape builders expose antialiased lines, tapered polylines, discs, rings, arcs, pies and rounded
  rectangles with gradients, dashes, feathering, glow and additive light. Registrations survive C live reload.
  Built-in lightning is available too. CPU rendering over a specified backdrop preserves additive light.
- Lumina now replays effect draws using Sprig's shared shader math, including offscreen layers and animated
  updates. Its demo combines markup, immediate UI and custom C++ effects. Host triangles have switchable analytic
  AA with an adjustable width. The GPU self-test checks two animation times and hard/antialiased triangles.
- New C99 examples and regression tests cover mixed UI input, virtualized collections, custom effects, callback
  failures, host-data release and live reload. The generated header and integration guide document the contracts.

## 0.93.1 — Smaller modules, with the same behavior

- Split the six Rust files nearest the 1500-line limit by responsibility: the window host, GPU uploads and
  capture, C document input and density, SVG parsing, text-field keyboards, and GPU parity tests. Rendering,
  input and the C ABI keep the same behavior, and every existing parity test remains.
- Rust callers of `sprig-capi` now find pointer, key, text and gamepad calls in `input`, drag calls in `drag`,
  and screen-density calls in `density`, instead of `document`. The generated C header retains the same
  declarations, organized into those sections.

## 0.93.0 — Focus domains

- **Documents can share each user's focus in a `FocusDomain`, apart from documents that keep their own.** An
  editor's panels, each its own document, join one domain: when an element is focused in one, that user's focus
  leaves the others, so at most one panel has it. A game's UI playing inside the editor goes in another domain,
  or in none, and focuses its own widgets without moving the editor's focus. Without a domain, every document
  keeps its own focus, as before. The document that lost the focus reports `focused(user) == None` at once. Its
  element lets go of `:focus`, editing and its on-screen keyboard at its next `update` or `input`. Users stay
  apart, and the domain is a thread-safe handle. A dropped document lets go of its focus, and live reload carries
  the domain and its focus over to the new page. See [input](docs/input.md).
- **Focus in the C API.** `sprig_focus_domain_new`, `_free` and `_is_focused`, `sprig_document_join_focus_domain`,
  and two calls C hosts didn't have: `sprig_document_focused` and `sprig_document_focus`.

## 0.92.1 — Text on Direct3D with FXC again

- **0.92.0 drew no text on Direct3D when shaders were compiled with FXC.** FXC is the older Direct3D compiler, which
  wgpu uses when DXC isn't there and which the Windows CI runners use. The joined-side test 0.92.0 added to the
  image case, a comparison and a select, made FXC drop every glyph and distance-field draw from the shader. The
  test is now steps and mixes, which FXC compiles correctly. Text parity passes on WARP with both compilers.
  0.92.0 was never tagged.

## 0.92.0 — Border images without seams, and game and editor UI in the hero

- **A border image's nine pieces meet without a seam.** Each piece was its own image, antialiased on all four
  sides, so where two met at a fraction of a pixel or at an angle (a turned panel, a frame drawn at a width its
  cut doesn't divide) each covered the pixels along the cut only partly and what was under the frame showed
  through as a line at every cut. `Cmd::Image` now carries `joins`, the sides another image meets edge to edge.
  A pixel on a joined side goes wholly to the piece its center is in, so the two split it between them exactly.
  Only the frame's outer sides are antialiased. This holds on the GPU and in the CPU reference, and through
  `space` and no-`fill` frames, whose gaps and open middles still end antialiased. In the C API, the image flags
  in `aux1[2]` gain `SPRIG_IMAGE_JOIN_TOP` and the three after it.
- **The README's picture shows textured and editor UI.** The pile now has these pieces:
  - A quest panel framed by one small texture cut in nine.
  - A MOBA ability bar made entirely of painted textures: a frame and the slots' frames cut in nine, icons from
    one sprite sheet by `#xywh=`, a portrait in a gold ring, cooldowns swept by a conic gradient.
  - An inspector window in the editor flavor's look, with a hierarchy tree, vector fields, a drag slider,
    checkboxes, a color field and a combo.
  
  `scripts/hero-art.py` paints the textures.

## 0.91.1 — The HLSL shaders compile again

0.91.0 wasn't released: the antialiased tile edge it added picked between vectors on a vector of bools, which
naga writes as a ternary HLSL doesn't take, so the C API's shaders didn't compile. Each axis is picked on its
own now. This release carries 0.91.0.

## 0.91.0 — Fills that meet borders cleanly, and presses read where they land

- **A fill against its parent's border shows nothing between.** Each shape is antialiased on its own, so where a
  child's opaque fill met its parent's solid border edge to edge (a progress bar's fill in its track, a
  slider's), the two covered the pixels along the seam only partly between them and the track showed through, a
  light line along a turned bar. A box whose border hides what's under it (solid, opaque, 2px or more all round)
  now lays the border's color under the edges of each opaque child touching its padding edge, before its clip,
  so a child its `overflow` cuts gets it too. Changing such a child patches its parent with it.
- **Background layers end antialiased.** A layer that doesn't repeat (`linear-gradient(...) 0 0 / 52% 100%
  no-repeat`) ended hard at its tile's edge, stair-stepped on a turned box; it now ends antialiased, on the GPU
  and in the CPU reference alike.
- **Presses map into boxes the way hit testing does.** A color picker in a moved window put its thumb up and to
  the left of the pointer by the window's offset: `Document::set_translate` isn't a CSS transform, so the
  picker's fixed popup is drawn without it, but `drawn_rect` walked the element's DOM ancestors and added it,
  placing the popup off its swatch and mapping the press back by the same amount. `drawn_rect` and
  `element_rect` now walk the boxes an element is drawn inside, as paint and hit testing do. New:
  `Document::point_in(node, x, y)`, a page point (as `Press` and `Drag` carry) in the element's own border box,
  and `Document::fraction_in(node, x, y)`, the same as fractions across and down it, held to 0..1, so a widget
  reads its value with no pixels to get wrong (`sprig_document_fraction_in` in the C API). Sliders, the color
  square and strips, and splitters in sprig-widgets and sprig-im use it; sprig-components drops `along`, and
  `split_fraction` takes a fraction.
- **A box that starts or stops clipping its overflow is drawn again.** Turning `overflow: hidden` on or off kept
  the list as it was, clip and all; it builds again now.
- **The hero's bars and slider** are plain fills in bordered tracks again.

## 0.90.2 — The hero held to the CPU reference

0.90.1 wasn't released: its new hero failed the check that the GPU draws each example as the CPU reference does.
A blurred card crossed the page's top edge, and the CPU reference blurs only what's inside the target (reading
transparent past it) where the GPU blurs what's drawn up to the blur's reach; the card stays on the page now, and
the difference is on the roadmap. This release carries 0.90.1 and 0.90.0.

- **The hero's bars and slider** draw their fills as background layers under a ring drawn over them, out of the
  way of the edge where a child's fill meets its parent's border.

## 0.90.1 — Linked sheets in page order, seamless hard shadows, more HTML elements, a new hero

0.90.0 wasn't released (its CI failed a format check); this release carries it.

- **No seam between a border and its shadow.** A box's outer shadow is cut out under the box, and its
  background is painted under its border, each along the same antialiased edge as the border: two layers that
  each cover part of an edge pixel add up short of the whole, so a hard shadow the border's color showed a light
  seam along it, plainest on a rotated card. When the edge is opaque (a solid background, or solid borders 2px
  wide or more all round) the shadow's hole is a pixel smaller, and under such a border so is the background,
  each edge hidden under solid paint. A border that turns see-through brings the background back out to it.
- **Linked style sheets cascade in the page's order.** A `<link rel="stylesheet">` loads after the page opens,
  and its sheet used to go after every `<style>` block, so a `<style>` written after a link lost to it. Each
  link's sheet now takes its place among the blocks (`StyleLink::after_blocks`), as in a browser; a host's own
  `set_stylesheet` still goes last.
- **More HTML elements.** Inline: `kbd` and `samp` (monospace), `var`, `cite` and `dfn` (italic), `mark`
  (highlighted), `s` and `del` (struck through), `u` and `ins` (underlined), `abbr` (dotted underline with a
  `title`) and `time`. Blocks: `blockquote` and `figure` (indented 40px each side), `figcaption`, `dl`, `dt`,
  `dd` (indented 40px) and `address` (italic). They were drawn as plain runs with a warning before.
- **A new README hero and social card,** one page drawn by Sprig (`examples/hero.html`, rendered at 2x for the
  README and 1x for the card): the three ways to write a UI (HTML and CSS, immediate mode, declarative widgets)
  beside a bin of every kind of UI, with `filter: blur()` and a `backdrop-filter` glass panel in the pile.
- **The design doc's pipeline is an illustration** (`docs/pipeline.svg`) of the three threads, the four stages
  with their dirty bits, the frame delta and the GPU scene.

## 0.90.0 — List boxes: `select multiple` and `size`

- **List boxes.** A `select` that's `multiple`, or has a `size` over 1, shows its options all the time: `size`
  rows of them (4 by default) in a `sprig-list` box that scrolls, groups and disabled options as in the
  drop-down's list. Its chosen options match `:checked`, and the one the keys are on has class `active`.
- A click chooses an option, and only it. In a `multiple` one, a Ctrl (or Command) click adds an option or lets
  it go, and a Shift click chooses the run from the last clicked. The arrow keys, Home and End choose as they
  move; with Shift they choose a run, and with Ctrl they only move. Space adds or lets go, and Ctrl+A chooses
  them all. The option the keys reach is scrolled into view.
- `Document::selected_options`, `option_selected` and `set_option_selected` read and set the choice, and C has
  `sprig_document_option_selected` and `sprig_document_set_option_selected`. `select_option` adds to a
  `multiple` select's choice; `value` is the first chosen option's.
- Options added, removed or changed remake the list, keeping its scroll offset and what's still there; setting
  `multiple` or `size` turns a drop-down into a list box and back. Live reload keeps all a `multiple` select
  chose.
- `examples/input.html` has a Choices card with a drop-down and a list box.
- Not yet: typing to jump to an option, and dragging to choose a run.

## 0.89.0 — Text wraps around floats

- **Text wraps around floats.** A paragraph beside a left or right float sets its lines in the room the float
  leaves, line by line, and lines below the float's bottom get the whole width back. A word too wide for the
  room beside a float moves down past it. `text-align` aligns each line within its room.
- Text is now laid out in its parent's block formatting context, so floats from earlier siblings reach it, and a
  child whose top margin collapses through its parent no longer measures floats from the wrong height.
- Moving, resizing or removing a float, or changing the text beside it, lays the text out again, and updates
  match a fresh frame.
- Not yet: `float: inline-start` and `inline-end`, floats inside inline content, and inline boxes in a line
  beside a float.
- Glyphux 0.12.0 sets the lines (`paragraph::layout_around_into` with `Band`s).

## 0.88.0 — `::before` and `::after`

- **Generated content.** `::before` and `::after` (and the one-colon `:before` and `:after`) end a selector and
  count as a type in its specificity. `content` takes `normal`, `none`, strings (with CSS escapes, `"\2713"`)
  and `attr(name)`. A pseudo-element with content that isn't `display: none` is a box laid out as the element's
  first or last child: inline text in its line, or a block, flex or grid box of its own. `content: ""` with a
  size and a background makes a decorative bar or dot.
- Their styles inherit from the element and are kept in its computed style (`ComputedStyle::generated`), so a
  restyle that changes them changes the element. The document makes each a node tagged `::before` or `::after`
  whose parent is the element but which is in none of its lists of children (`Tree::generated`,
  `Tree::rendered`): selectors, the tree's own walks and the C API don't see it. A box made or taken away is a
  splice; one restyled or retexted (an `attr()` whose attribute changed) changes in place, and updates match a
  fresh frame.
- A pointer over generated content is over its element.
- Not yet: transitions and animations on them (a warning says so), quotes, counters and images in `content`.
- `examples/inline.html` has a card drawn mostly from generated boxes.

## 0.87.0 — Inline padding, borders and margins move text

- **An inline element's padding, border and margin** at its start and end take room in its line: the text after
  them moves over, and lines break as if they were glyphs. A tag or `code` span no longer has its background
  painted over its neighbors.
- Broken over lines, an inline element is sliced: its start padding, border and rounded corners only on the line
  it starts on, its end's only on the line it ends on.
- Percentages of inline padding and margins resolve to nothing.
- Glyphux 0.11.0 lays the edges out (`Span::edges`).

## 0.86.0 — vertical-align

- **`vertical-align`** moves text and inline boxes off the baseline: `sub`, `super`, `middle`, `text-top`,
  `text-bottom`, `top` and `bottom`, plus lengths and percentages of the line height. Nested spans add up, and
  a raised piece makes its line taller instead of overlapping the line above.
- `sub` and `sup` elements are new in the markup, drawn smaller and lowered or raised.
- Glyphux 0.10.0 places the raised pieces (`Span::vertical_align`).
- Raised text's background, borders and decorations still sit on the line's baseline, not its own.

## 0.85.3 — Combo boxes center their text

- A combo box (the widgets' and components' picker) centers its choice up and down in its button, in every
  flavor; it sat at the top.

## 0.85.2 — Inline images and icons

- **An `img`, `svg`, `canvas` or `lottie` styled `display: inline` or `inline-block`** sits in its line of text
  as an inline box, its bottom edge on the baseline, and lines break around it. They stay blocks by default
  (a browser makes them inline), so existing pages don't change.

## 0.85.1 — Text paint back to one pass

- Text with no inline boxes copies its glyphs in one pass again; since 0.85.0 every glyph of every text was
  checked for an inline box's placeholder.

## 0.85.0 — Inline boxes

- **`display: inline-block`, `inline-flex` and `inline-grid`** (G10). The box sits in its line of text, and lines
  break around it as they do around a word.
  - It's as wide as its content, up to the room the line has, unless it has a width (shrink to fit, as in CSS).
  - It sits on the line's baseline: an inline-block by its last line of text (however deep), an inline-flex or
    inline-grid by its first item's (that item's bottom edge if it has no text), and one with no text, or that
    clips, by its bottom margin edge. A box taller than the line makes the line taller.
  - Floated, absolutely positioned, or in a flex or grid container, it's a block, as in CSS.
  - `vertical-align` is still to come.
- New sample: `inline.html` (keyboard keys, badges and a person chip in a paragraph).
- `sprig_text::TextRun` has a new `inline_box` field (`Option<Box<sprig_text::InlineBox>>`), and
  `sprig_layout::InlineText::has_boxes` says whether a text holds inline boxes. This needs Glyphux 0.9.0.

## 0.84.2 — Animation stress page 20× faster

- **Thousands of animations play many times faster.** On the playground's animation stress page (4,800 tiles,
  14,400 animations) a frame's update took 23 ms on the bench and now takes 1.1 ms; no other scene moved.
  - `Document::set_time` marks which tracks the painted commands draw with once, instead of searching every
    animated command for each transform track (a cost that grew with the square of the page, since 0.40.0).
  - Buffer writes that follow on from the last write of the same records join it: the page's 4,800 transform
    writes are one copy a frame, not 4,800 (each one a WebGPU call in a browser).
  - Animation events find each animation's report by walking the reports in element order.
- **The playground's CPU drawing moves with GPU-played animations.** Without WebGPU, a page whose every animation
  plays from the clock on the GPU never redrew. `sprig_web::Page::cpu_behind` says when the CPU must draw again.
- The bench has a Sprig-only `stress` scene: the stress page as the playground runs it.

## 0.84.1 — Popups placed before they're seen, dragged cards on top

- **A popup is unseen until it has been placed by its size.** A color picker opened near the bottom of the window
  used to show below its chip for a frame and then jump above it. Now it's first seen where it belongs. Until its
  first placement the popup has the class `sp-placing`, which the theme draws at `opacity: 0`, so it still takes
  focus and clicks in its first frame.
- **A dragged element paints above the page.** The UA sheet gives `:dragging` `position: relative` and the top
  `z-index`, so a dragged card stays over its neighbors and the other columns.
- The drag sample's tasks have a six-dot grip, which turns blue on hover and while dragging.
- A watched leaf (text that changes) keeps each recorded answer in 28 bytes instead of a whole layout output.
  Live numbers holds 192 KB less (−3.1%); no scene is slower.

## 0.84.0 — Word breaking

- **`overflow-wrap` and `word-break`** (G9), inherited as in CSS. `word-wrap` is read as `overflow-wrap`.
  - `overflow-wrap: break-word` breaks a word too wide for its line where it overflows. `anywhere` does the same,
    and also lets the word's letters count alone when the box sizes to its content (`min-content`, a shrinking flex
    item).
  - `word-break: break-all` breaks words anywhere to fill each line. `break-word` reads as `overflow-wrap:
    anywhere`, and `keep-all` as `normal`.
- **A word too wide for its line now overflows it by default, as in CSS.** Earlier versions always broke it. To
  get that back, set `overflow-wrap: break-word` on the page (`html { overflow-wrap: break-word }`). A `textarea`
  still breaks words, as browsers' do.
- `sprig_text::ParagraphParams` has a new `break_words` field (`sprig_text::BreakWords`), and `sprig_text::widest_cluster`
  gives the min-content width of text that breaks anywhere. This needs Glyphux 0.8.0.
- Conform: 6490 cases pass (4 more: blocks in fixed grid cells whose words no longer break).

## 0.83.2 — Leaves keep no layout cache

- Boxes holding only text no longer keep a layout cache of their own: their text already keeps what it measured.
  Only boxes that hold other boxes take one, the first time it's used. Scrolling holds 3.0 MB less (−6.4%), Idle
  0.7 MB less (−4.4%), and Restyle and Resize 0.7 MB less each, with no scene slower.

## 0.83.1 — Left-out end tags

- End tags HTML lets a page leave out are read as HTML reads them: `<li>a<li>b` is two items and
  `<select><option>red<option>green</select>` two options, not one inside the other. The same goes for `option`
  before `optgroup`, `dt` and `dd`, `tr`, `td` and `th`, and `p` before a block (`div`, a list, a heading, another
  `p`). Each is a warning, `implied-end-tag`, and so is one closed by its parent's end tag or the end of the page.

## 0.83.0 — Big and scaled text from distance fields

- **Big text draws from multi-channel distance fields.** A glyph run at 48 device pixels and up (its font size
  times its transform's scale, without blur) samples one field per glyph, 64 texels to the em, kept in the image
  atlas beside images. One field serves every size and zoom, so headings and zoomed text stay sharp without a
  coverage mask per size. Smaller text keeps hinted masks. The CPU reference and the GPU sample fields the same way.
- Glyphs whose strokes overlap (A's apex, the notch of M, the bar of $) are merged into the outline of what they
  fill before their field is made, so crossings leave no specks or holes. This needs Glyphux 0.7.1, which fixes
  merging where curves cross at a shallow angle.
- The C API names the new instance kind `SPRIG_KIND_FIELD`, and the HLSL port draws it.
- **Faster restyles that only change colors.** A box restyled in its colors alone (a theme switch, a hover color)
  has its fill and border colors rewritten in place instead of being painted again: Restyle is about 11% faster and
  uses 0.8 MB less. Boxes with shadows, images, filters, transforms or scrolling are still patched whole.
- A page is searched for form fields only when it has an `input`, `select` or `textarea` tag (Startup −1.6%).
- `sprig_style::StyleChange` has a new `recolor` field, and `sprig_paint::patch` takes the recolored nodes.

## 0.82.0 — Live reload keeps what users did

- **`Document::keep_state_from(old)`** carries what users did in an earlier version of a page over to a new one,
  before its first update: scroll offsets, each user's focus (shown as keyboard focus if it was), the text
  selection, and what's been typed, checked and picked. Elements are matched by `id`, or by their place under the
  nearest element with one, so an edit elsewhere in the page doesn't lose them. A control whose markup changed
  (its `value`, its text, its options) takes the new markup's value.
- `sprig view` reloads this way, and the C API has it as `sprig_document_keep_state_from`.

## 0.81.0 — Data binding in markup

0.80.0 wasn't released, as its checks failed: its text areas come out in this release.

- **`sprig_bind::Model`** lets a page's markup say what it binds. Name values (`Model::value`), records whose fields
  markup reads (`Model::record`) and lists (`Model::list`, of any `Record`), then `Model::bind` a subtree:
  - `{{expr}}` in text shows the expression.
  - `data-if="expr"` hides the element (`hidden`) unless the expression is true.
  - `data-class-NAME="expr"` keeps a class on while it's true; `data-attr-NAME="expr"` sets an attribute (`false`
    leaves it off, `true` sets it empty).
  - `data-value` and `data-checked` bind a text field's, slider's, select's or text area's value, or a checkbox's
    or radio button's check. When the expression is a bare name, they bind both ways through
    `Bindings::take_events`, made from the control's value by `ToValue::from_value` (so a slider writes an `f32`).
  - `data-for="item, i in items"` copies the element once per record where it was, adding and taking away copies
    at the end as the list grows and shrinks. Lists next to each other keep their order. A list inside another
    isn't bound yet, and controls inside a list bind one way.
- **Expressions** have names and fields (`item.name`), numbers, quoted text, `true` and `false`, arithmetic (`+`
  joins text), comparisons, `&&`, `||`, `!`, `?:`, parentheses, and `t(key, ...)`, `fixed(x, digits)` and
  `round(x)`. A list's name alone is its length.
- **Localization hook:** `Model::translate` takes a function that writes a key's text; `data-t="key"` and
  `t('key', args)` show it, with `{0}`, `{1}` filled from the arguments (the key itself when there's no text).
  `Model::locale_changed` runs every translation again at the next flush.
- What can't be bound (an expression that doesn't parse, a name the model doesn't have, a field read from a plain
  value) comes back in `Bound::errors` with its node, and the rest of the page is bound.
- Each binding is an ordinary binding: it runs only when what it read changes, and the document's setters skip
  what's unchanged.
- `Document::take_template` takes an element out of the page as a template.
- **Less memory per box and per text:** paint records take 36 bytes (were 72), text positions in the paint index
  8 (were 16), text cache entries 104 (were 128) and layout caches 176 (were 192), with debug builds checking the
  places worked out again. The scrolling page holds about 2.4 MB (4.8%) less; timings are unchanged.

## 0.80.0 — Text areas

- **`<textarea>`** is a text field over several lines, edited by each user apart as fields are.
  - Its value wraps in its box, keeping line breaks and tabs, and the textarea is a scroll container: it
    scrolls to keep the caret in view when a caret moves, and otherwise stays where the wheel or its scroll bar
    put it.
  - Enter types a line break. Up and Down move the caret a line, as near its x as that line has; on the first
    line Up goes to the start, and pressed again there it moves the focus on (Down likewise), so a d-pad can
    leave. Home and End go to the ends of the caret's line. A click lands on the line under it.
  - A selection over several lines is drawn as up to three boxes: the first line's end, the lines between and
    the last line's start. Each caret is as tall as its line.
  - Its text in markup is its starting value: tags in it are text, character references are read, and a line
    break right after `<textarea>` is left out, as in HTML. That text is kept in a hidden `sprig-default` box,
    which a copy (`insert_clone`) starts from; text put into it later becomes the value until a user edits.
  - `placeholder`, `maxlength`, `disabled`, `Document::value` and `set_value`, pastes (with their lines) and
    input method compositions work as in a field. The user-agent sheet sizes it 180 by 2.4em (two lines); size
    it with CSS, as `rows` and `cols` aren't read.
  - Words too long for a line run past it, as Sprig doesn't break words yet.

## 0.79.0 — Editor controls in every front end

- **Color pickers** (`color`, `color3`): a chip and its hex code, opening a square of saturation and value, hue and
  opacity strips, the channels as drag fields and the hex code to type.
- **List boxes** with one or many chosen (`list_box`, `list_box_multi`): a click, Ctrl and Shift clicks, the arrow
  keys, Home and End (Shift extends the choice).
- **Tables** (`table`): a heading's click sorts, its edge sizes its column, and a press selects a row. Only the rows
  in view are built. In immediate mode a cell holds any widgets; `sprig::widgets` tables take `TableVars`, sit on
  `VirtualList` and show their rows in the order a compare function puts them.
- **`sprig::widgets` has every tool control immediate mode has**: drag fields and vectors, toggles, searchable
  pickers, menu bars and context menus, splits and panes, panels, tabs, toolbars, status bars, tooltips, property
  grids, tree views and logs, and `ui!` writes them.
- Tool buttons and tree rows take inline SVG icons, with a set in `sprig_components::icons`. Popup placement, search
  matching, split sizes and log levels are shared by every front end.

## 0.78.0 — Drop-down lists

- **`<select>`** is a drop-down list of its `<option>`s, which `<optgroup>`s group under a heading (`label`).
  - It shows its chosen option's `label` or text. The chosen one is the last with `selected`, or else the first
    that isn't disabled, and it matches `:checked`.
  - A click, Space or Enter opens its list (`:open`): fixed under it, or over it when there's no room below,
    drawn above everything and outside its scroll containers' clips, and following it as the page scrolls. A
    click on an option, or Enter on the highlighted one, chooses it; Escape, Tab or a press anywhere else closes
    the list without choosing. Disabled options, and those in a disabled group, can't be chosen.
  - Closed, the arrow keys choose the option before or after, and Home and End the first and last. Open, they
    move the highlight (class `active`).
  - Each choice is a `KeyOutcome::Edited` of the select. `Document::value` is the chosen option's `value` (or
    its text), `set_value` chooses by value, and `selected_option`, `select_option` and `is_open` read and set
    the choice. In C: `sprig_document_selected_option`, `sprig_document_select_option` and
    `sprig_document_is_open`.
  - Options added, removed or relabeled, and `selected` set, are taken in by the next update, an open list
    included.
  - The box, its arrow and its list are elements the user-agent stylesheet draws (`sprig-shown`, `sprig-arrow`,
    `sprig-picker` with `sprig-option`s and `sprig-group`s), for a page to restyle.
  - One choice at a time: `multiple` and `size` list boxes aren't there yet.
- The C API's checkbox functions moved to the header's new controls section, with the select ones.

## 0.77.1 — Less memory per box

- Boxes that draw no background, border, border image, shadow or backdrop skip working out their shape: Restyle
  is about 3% faster.
- Layout boxes (104 bytes, from 136), text leaves (184, from 200), layout caches (192, from 208) and DOM nodes
  (152, from 160) take less memory: Scrolling uses about 4% less and Idle about 3% less.

## 0.77.0 — Checkboxes, radio buttons and sliders

- **`<input type="checkbox">`, `type="radio"` and `type="range"`** are controls now, not text fields with a
  warning.
  - A click, Space (toggling on the way up, as a button activates) or a gamepad's press toggles a checkbox and
    checks a radio button. Checking one unchecks the rest of its group: the radio buttons with its `name` in its
    `form`, or outside any. The arrow keys move the check through a group, skipping disabled ones, and the focus
    goes with it.
  - A `<label>` activates the checkbox or radio button it names with `for`, or else the first it holds.
  - A slider reads `min` (0), `max` (100, never below `min`), `step` (1, or `any`) and `value` (halfway when
    left out), and keeps its value in bounds and on a step: `step="0.1"` reads `0.3`, not
    `0.30000000000000004`. A press jumps it to the pointer and a drag follows, past the ends too; a touch moving
    along it moves it, and one moving across scrolls. Its arrow keys move it by a step, Page Up and Down by a
    tenth of its range, Home and End to its ends.
  - Each change is `KeyOutcome::Edited` and `EventKind::Edited`. `Document::checked` and `set_checked` read and
    set the check, `value` and `set_value` a slider's number as text, `Document::range` its bounds as numbers.
    The `checked`, `value`, `min`, `max` and `step` attributes set them too.
  - `:checked` matches. The marks are elements, so a page restyles them: `sprig-check` in a checkbox or radio
    button, and `sprig-track` holding `sprig-fill` and `sprig-thumb` in a slider. The check and the dot are
    sized as shares of their box, so a bigger checkbox gets a bigger check.
  - An input whose `type` changes from one kind to another is made again, live frame equal to a fresh one.
- **C API:** `sprig_document_checked` (1, 0, or -1 for a node that's neither) and `sprig_document_set_checked`;
  `sprig_document_value` reads a slider's number. The ABI is unchanged; these are new functions.
- **Fixed:** a copy of an `input` (`Document::insert_clone`) held its original's text box beside a new one.
- `select` and `textarea` come next.

## 0.76.0 — Editor controls and flavors

- **Tool controls in `sprig-im`**, for game editors and tools:
  - drag fields (`drag`, `drag_int`: Shift scrubs 10 times faster, Alt 10 times slower; click or Enter types a
    value, Escape cancels);
  - `vec2`/`vec3`/`vec4` with colored axes, and `toggle`;
  - pickers (`combo`, `combo_enum`, `combo_with`) that grow a search box past nine items;
  - `menu_bar`, `menu` with submenus, `menu_item`, `menu_check` and `context_menu`;
  - `tabs`, `split_h`/`split_v` with `pane`, `panel`, `toolbar` with `tool`, `icon` and `tool_separator`,
    `status_bar` and `tooltip`;
  - property grids (`props`, `prop`, `prop_group`, and `inspect` for anything implementing `Inspect`);
  - `tree_view`/`tree_item` with arrow keys, Home and End, building children only while open;
  - `log`, which builds only the lines in view and stays scrolled to the end.
- **Flavors:** the components read every color, type size and row height from tokens on `.sp-root`, and
  `components::set_flavor(doc, Flavor)` swaps them all at once:
  - `Editor`: dark and dense, neutral grays so a viewport's colors read true, one blue accent, 12 px type, 20 px
    rows, square corners, no transitions;
  - `EditorLight`: the same sizes on light grays;
  - `App` and `AppDark`: 14 px type, 32 px rows, soft corners and a focus halo;
  - `Hud`, for in-game menus: a see-through page, translucent panels, 16 px type and 40 px rows for a couch, an
    amber accent, and 3 px focus rings for controller focus;
  - `Base`: the look from before flavors.

  docs/design.md compares the controls with what Dear ImGui and Slate offer, as a roadmap, and gives each flavor's
  reasons.
- **Samples:** `sprig view editor.rs` is a game editor (menus, toolbar, hierarchy, viewport, inspector, log,
  status bar and a flavor picker), and `gallery.rs` shows every control. `sprig render`, `check` and `dump` take
  the Rust samples too.
- **Core:** `EventKind::Key` and context-menu events reach widgets; `Document::modifiers(user)` gives the keys
  held; `navkeys="app"` keeps the arrow keys, Home and End for the app's own widget instead of moving focus.
  Drag-field scrubbing and tree keys live in `sprig-components`, so immediate-mode and retained controls share them.
- **Fixed:** hiding or removing one scroll container while another is shown panicked in a live frame; it paints
  the frame afresh now. `line-height: calc(var(--row) - 2px)` and other math of lengths were dropped as invalid.

## 0.75.1 — Unreal Engine 5.8 example

- **Unreal Engine 5.8 example** (`examples/unreal`): Sprig pages as a Rust UCLASS through Ferreal. They draw with
  Sprig's paint shader as an Unreal global shader, through a render-graph backend that uploads only what changed,
  `backdrop-filter` included. Input is forwarded. `-SprigSelftest` checks every frame against the CPU renderer:
  19 frames, worst channel difference 2. `-SprigShot=<png>` saves a screenshot. Custom effects and host canvases
  aren't drawn in Unreal yet; CI can't build the example, since that needs an Unreal install.
- The generated HLSL has no typedefs, so Unreal's shader preprocessor compiles it; `sprig-capi-gen` refuses shader
  math that would bring them back (arrays built in a function, where a vector does).
- `scripts/bump.sh` also moves the lockfiles of the bench and the Godot and Unreal examples.

## 0.75.0 — Game art: sprites, tints and border images

- **Sprites:** any image address takes a media fragment, `#xywh=x,y,w,h` (pixels, or `pixel:` / `percent:`), and
  names that region of the file: `<img src="ui.png#xywh=32,0,16,16">`, `background: url("ui.png#xywh=0,16,8,8")`,
  `border-image: url("ui.png#xywh=48,0,24,24") 8`. The file is loaded once for all its regions. A sprite is as big
  as its region (an `img`'s natural size), and blending at its edges never reaches the next sprite on the sheet,
  in any mip level.
- **`image-tint: none | <color>`** multiplies an element's images (its `img`, background images and border image)
  by a color: a hover flash, a team color, a disabled gray, or `currentColor` for one-color icons that follow the
  text. It's set instantly; it doesn't transition yet.
- **`border-image`** and its longhands (`-source`, `-slice` with `fill`, `-width`, `-outset`, `-repeat` with
  `stretch`, `repeat`, `round` and `space`): a nine-slice frame drawn in place of the border whenever its image is
  loaded, as CSS Backgrounds draws it. A gradient source is taken but not drawn yet.
- `Cmd::Image` has the image's `region` and a `tint`. The paint shader takes the region through the atlas corner
  and size it already had and the tint in the image instance's last word (`aux1.w`, rgba8), so hosts that build
  their shader from Sprig's HLSL get both with no change; the instance layout and the C ABI are the same.
- `Media::images` and `Media::sprite` give a `Sprite` (an image and its region) in place of a bare image.
- The GPU matches the CPU on sprites (scaled, pixelated, tiled, from a smaller mip level), tints and every kind of
  border image, at 1x, 1.5x and 2x.
- Faster (from the cloud perf hunt): restyles share styles by their matched-rule set rather than comparing rules
  (Restyle about 6% faster); fills and borders that only change color are recolored in place when patching (Restyle
  about 17% faster); buffer writes are staged straight into mapped memory (Resize about 6% and Startup about 8%
  faster); recycling a frame's commands touches only those holding paths (Resize about 2% faster).
- `examples/godot`: Sprig pages in Godot 4.4+ through godot-rust (gdext), drawn on Godot's RenderingDevice with
  the paint shader translated to SPIR-V; input, `backdrop-filter` (glass over the 3D scene through a
  `SprigView.scene` SubViewport), and a self-test that checks 14 pages against the CPU renderer on Vulkan and D3D12.
- G5 is done.

## 0.74.1 — One list-keeping helper

- `ScaledList` (sprig-document, and the `sprig` facade): a front end's display list at its device scale, brought
  up to date by each frame's `Damage`. `update` says what the renderer does with the frame (`ListChange::Time`,
  `Patch`, `Splice` or `Full`). sprig-host, the web playground and the C API used to work that out with three
  copies of the same code; now they all use it, and so can an engine integration.
- `Document::set_text` takes an element too, and sets its first text child's text, as the C API's
  `sprig_document_set_text` does. Before, it did nothing for an element.

## 0.74.0 — Backdrop filters

- `backdrop-filter` works, with the same functions as `filter`: what's under an element is filtered in its border
  box, cut to its rounded corners, under its background. Frosted glass is `backdrop-filter: blur(8px)` with a
  half see-through background.
- It blurs everything under it: the page, the host's drawing in canvases, effects, and the engine's frame or
  backdrop color under the page.
- On the GPU, the target is copied at the moment the glass is drawn. A new pass item, `PassItem::Backdrop`, ends
  the render pass, copies the box's clip (grown by the filter's reach) out of the target into a pass of its own,
  draws the filter's passes after it, and goes on drawing over what the target holds. Those passes are `late`:
  backends draw them at the item, not with their target's other passes. The result composites inside the box's
  clip and fades.
- **Hosts:** the target needs to allow copies out (`COPY_SRC` in wgpu, transfer source elsewhere); one that
  doesn't shows nothing under the glass. sprig-wgpu's layer textures allow copies out now.
- **C API, ABI 3:** `SPRIG_ITEM_BACKDROP`, `sprig_core_backdrop_copy` (`SprigBackdropCopy`: the rectangle, where
  it lands, whether to clear first, and the passes to draw), and `SprigPass::composited` 2 for the late passes.
  The C example does it on the CPU (and draws blur passes and color matrices now); the Lumina host with a
  texture copy.
- The CPU renderer copies what's under the box, as far as the filter reaches, and runs the same steps (one step
  runner for `filter` and `backdrop-filter` now). Redrawing only what changed, a change under a backdrop redraws
  the backdrop where it reads it.
- The GPU matches the CPU on every backdrop, under transforms, opacity and clips, at 1x, 1.5x and 2x, patched,
  and over host canvases. The decoration example has a row of glass.
- G4 is done.

## 0.73.0 — Filters

- `filter` works: `blur()`, `drop-shadow()`, `brightness()`, `contrast()`, `grayscale()`, `hue-rotate()`,
  `invert()`, `opacity()`, `saturate()` and `sepia()`, in any number and order.
- The element draws into a pass the size of what it draws, grown by the filter's reach and cut to what can show.
  What clips the element cuts the filtered result, not what goes into it. The color functions in a row become one
  4x4 matrix, applied by the composite that reads the pass, so `filter: grayscale(1)` costs one layer.
- A blur is two more passes, along x then y (taps to three sigmas, 512 pixels at most). A drop shadow is one pass
  more: the content blurred, moved and colored, with the content over it. The color functions next to a blur fold
  into it, as linear steps commute with a Gaussian blur.
- The CPU renderer draws filters with the same taps and matrices, including when it redraws only what changed: a
  change inside a filter redraws as far as the filter carries it. Its steps run only over what the filter's
  contents drew, grown by each step's reach, not the whole page.
- The GPU matches the CPU on every filter, under clips, transforms and opacity, nested, at 1x, 1.5x and 2x, and
  patched (new `sprig-wgpu` parity tests; the shared helpers moved to `tests/common`). The decoration example has a
  row of filters.
- Changing a filter's functions redraws its pass in place. Turning one on or off builds the list again. Filters
  don't transition yet.
- C contract: `SPRIG_KIND_BLUR` (12) with its flag `SPRIG_BLUR_DOWN`, and `SPRIG_LAYER_MATRIX` on a layer
  composite, whose matrix is the cold record its `stops` names. Both reuse the layer texture binding, so a backend
  binds nothing new. The HLSL is regenerated.
- A pass that two others read (a drop shadow's content, read by its blur and by the composite over it) is placed
  deeper than both, so it's drawn before either.

## 0.72.1 — A C host that draws canvases

- The C example draws two canvases: stripes of its own, in a flat canvas straight in its target (the render pass
  break) and in a rounded one in a layer, composited inside its corners by the shader's `SPRIG_KIND_HOST`. It
  checks the stripes show, and compares the rest of each frame with the CPU renderer. That finishes G3.

## 0.72.0 — See-through by default

- A page with no `html` or `body` background is see-through: what's under it shows, an engine's frame or the
  desktop. `DisplayList::canvas` is the root's or the body's background as it is, or transparent. Before, it was
  laid over white.
- A canvas color is the root pass's first instance, drawn over what the root target held, so a backend no longer
  clears to it. A host drawing over its own frame now gets the page's background too, half see-through when it's
  half see-through. Recoloring it writes four bytes.
- `sprig_wgpu::Renderer::set_backdrop` clears the root target first. With none, the default, it's loaded. Sprig's
  window, the playground, the CLI's PNGs and the benchmarks use white, as a browser does.
- On the CPU, `cpu::render` is see-through too. `cpu::Renderer::set_backdrop` draws over a color, and
  `Image::over` lays a finished image over one.
- The C contract's step 4 loads the backend's own target or clears it to the host's backdrop. `sprig_core_canvas`
  is the page's color, for a host that wants to know it. The C and Lumina examples follow.
- Fixed: a change to the canvas color alone (the body's background, say) was `Damage::None`, so a GPU kept the old
  color until something else changed. It's a `Damage::Paint` with no ranges now.

## 0.71.1 — Less for a C host to write

- `sprig_key_name_glfw`, `sprig_key_name_sdl` and `sprig_key_name_win32` give the UI Events name of a key from
  GLFW's, SDL's (2 or 3) and Win32's codes, for `sprig_document_key`. Letters come back lower case, and
  punctuation as it is on a US layout.
- `sprig_document_wheel_lines` takes a wheel's notches: `SPRIG_WHEEL_LINE` (40) CSS pixels each, what Sprig's own
  window and browsers scroll. In Rust, `sprig_document::WHEEL_LINE`.
- `sprig_screen_density_for_window` measures the screen a native window is on from its EDID, as Sprig's own
  window does. It takes an `HWND` on Windows. On other systems it says the density is unknown for now.
- `SprigHostPlace::target` names the target a canvas is drawn in: 0 for the backend's own, else a layer. A backend
  whose layers have another format than its own target picks its pipeline by it. It fills the struct's padding,
  so the struct's size and the ABI are the same.
- The OS code that asks a screen for its size moved from `sprig-host` into a crate of its own, `sprig-screen`,
  which needs no window library. Both `sprig-host` and `sprig-capi` use it.
- The header generator writes `f32` constants.
- The Lumina example uses all four.
- 0.71.0 was never tagged: its CI stopped on a lint of the workflow file. This release carries it.

## 0.71.0 — Shaders an engine can take

- The paint and effect shaders come apart into the math and its bindings. `paint.wgsl` and `fx.wgsl` read the
  frame's records only through `sprig_*` accessors (`sprig_globals`, `sprig_clip`, `sprig_stop`, `sprig_atlas`,
  `sprig_xform`, `sprig_cold`, `sprig_image`, `sprig_layer`, `sprig_mask_layer`) and are entered by `sprig_vertex` and
  `sprig_fragment`; `paint_wgpu.wgsl` and `fx_wgpu.wgsl` bind them for wgpu. `sprig_render::SHADER_CORE` and
  `sprig_fx::SHADER_CORE` are the math alone.
- The math comes in HLSL too, translated from the WGSL by naga when `cargo run -p sprig-capi-gen` writes the
  header: `crates/sprig-capi/shaders/sprig_paint.hlsl` and `sprig_fx.hlsl`, with hand-written bindings beside them
  (`sprig_paint_bindings.hlsl`, `sprig_fx_bindings.hlsl`) that mirror wgpu's slots and flip y for Vulkan under
  `SPRIG_CLIP_Y_DOWN`. The HLSL compiles with dxc as HLSL 2021 and 2018, to DXIL and to SPIR-V, and with slangc;
  CI's `hlsl` job checks it on Windows. An engine writes only its accessors and entry points, about 80 lines,
  instead of porting 900.
- From C: `sprig_shader_wgsl_core`, `sprig_shader_hlsl` and `sprig_shader_hlsl_bindings`, and the same for
  effects (`sprig_fx_shader_*`), next to `sprig_shader_wgsl`. They live in the new `shaders` module.
- The render contract in `sprig.h` is stated in terms of the data rather than wgpu's bind groups: what each
  accessor reads, then how the wgpu renderer binds it, the clip space (+y up), and that every pass is begun and
  cleared even when all it holds is a host canvas.
- The Lumina example's `SprigPaint.slang` is bindings only, around the generated HLSL; its self-test still matches
  Sprig's CPU renderer.
- The WGSL picks per component where it used to pick whole vectors, which HLSL 2021 can't do. Frames are the same.

## 0.70.1 — The C header compiles as C++

- `sprig.h` compiles as C++ again. `sprig_document_insert_template` and `sprig_document_drop_template` called their
  template parameter `template`, which is a C++ keyword. The parameter is now named `source`. Only the name changed;
  the ABI is the same.

## 0.70.0 — The C API catches up

- A C host builds the page without markup: `sprig_document_body`, `sprig_document_create_element` (with its
  attributes as `SprigAttr`s), `sprig_document_create_text`, `sprig_document_insert_html`, `sprig_document_move`,
  `sprig_document_remove` and `sprig_document_insert_clone`; `sprig_document_template`,
  `sprig_document_insert_template` and `sprig_document_drop_template` copy a parsed element in with no parsing,
  for lists. `sprig_document_parent`, `first_child`, `next_sibling` and `tag` walk the tree.
- `SprigNode` is 64 bits, the node's generational id, and the C API's version is 2. A handle stays its node's
  while the node is in the page; once removed, it names nothing and calls fail with `SPRIG_ERROR_RANGE`, even
  after the node's slot is reused. Before, a document kept a table of every handle it had handed out, which only
  grew. `sprig_core_host_place` no longer takes the document.
- The event log from C: `sprig_document_set_event_log`, then `sprig_document_event_count` and
  `sprig_document_event` (`SPRIG_EVENT_ACTIVATED`, `_PRESS`, `_DROP` and the rest, positions in target pixels)
  once a frame; `sprig_document_animation_event` for where keyframe animations got to.
- Fonts and typing from C: `sprig_document_add_font` takes a face from memory, static or variable;
  `sprig_document_set_system_fonts`; `sprig_document_compose` for an input method's composition;
  `sprig_document_text_input` for the field being edited, its kind and its caret, to place a system keyboard or a
  candidate window; `sprig_document_commit_text` for a console's text prompt; and `sprig_document_cursor` for the
  mouse pointer to show.
- `NodeId::to_bits` and `NodeId::from_bits`, for handing a node across a boundary and taking it back.
- docs/engines.md covers building and reading the page from C. Engine textures sampled as images wait for L2 in
  docs/design.md; an engine draws into a `<canvas>` slot today.
- Every Rust file is under 1500 lines, split into modules by what their parts do, and `scripts/long-files.py`
  keeps it so in CI.

## 0.69.0 — Positioning as CSS does it

- `position: static` is its own value again, and the initial one: a static box's insets do nothing, and it doesn't
  hold absolute boxes. Before, `static` meant `relative`, so every box held what was absolutely positioned inside
  it. An absolute box is placed against its nearest positioned ancestor now, or one with a transform, an effect or
  containment, or else the viewport. A page that leaned on every box being positioned needs `position: relative`
  on the box it meant.
- `position: fixed`, placed against the viewport, unless a transform, an effect or containment holds it.
- `z-index`, with stacking contexts. Boxes with a negative `z-index` are drawn under their stacking context's
  in-flow content, positioned boxes over it, and those with a `z-index` of 0 or more over those, lifted out of
  boxes that don't make a stacking context. A flex or grid item's `z-index` counts when it isn't positioned.
- Paint and hit testing follow it: an out-of-flow box is drawn under its containing block, so a scroll container
  or a clip between them neither scrolls nor clips it, and a fixed box stays put as what's under it scrolls. Text
  changed inside such a box still lays out in place. Where it differs from a browser is in docs/design.md.
- examples/lumina: Sprig drawn natively in Lumina, a C++ engine on Vulkan with a bindless RHI, through the C API
  and a Slang port of the paint shader; docs/engines.md is what integrating into a foreign engine takes, and the
  gaps it found.
- The conformance suite passes 6486 of 6800 cases, 14 more.

## 0.68.0 — Screen density

- Sprig knows, or says it doesn't, how big a CSS pixel is on the glass. `ScreenDensity` is CSS pixels an inch with a
  `DensitySource`: `Measured` from the screen's own report of its size, `Guessed`, or `Unknown`, which is CSS's
  inch of 96 pixels, so there's always something to go by. `Document::set_screen_density`, `screen_density` and
  `inches(0.15)`, for a gesture measured in inches rather than pixels that are tiny on a dense phone.
- Input distances are inches now (`InputDistances`, `Document::set_input_distances`): how far a press moves before
  it drags, a finger's slop before it scrolls, and how near clicks land to count together. The defaults are the
  4, 8 and 4 pixels they were, on a screen of CSS's inch, so nothing moves until a host says the screen is denser.
- The winit window measures it: the monitor's EDID from the registry on Windows, CoreGraphics' display size on
  macOS, the EDID in `/sys/class/drm` on Linux. It tells the document when it opens, when its scale changes and
  when it moves to another screen, and throws away a size that disagrees with the screen's pixels. It prints what
  it found; `Options::screen_density` overrides it. The playground guesses (150 on a coarse pointer, 96
  otherwise), and `Playground::set_screen_density` takes what a page knows better.
- From C: `sprig_document_set_screen_density` with `SPRIG_DENSITY_MEASURED`, `_GUESSED` or `_UNKNOWN`,
  `sprig_document_screen_density`, `sprig_document_inches`, `sprig_document_set_input_distances`, and
  `sprig_edid_size_mm` for an engine that has a monitor's EDID bytes. Android and iOS helpers come with a mobile
  host (see docs/input.md for what each system offers).

## 0.67.2 — Transforms at any display scale

- Animated transforms turn about their own boxes again in a native window on a display scaled past 100%. The
  threaded host sends each frame to its render thread as a `FrameDelta`, which scaled the commands to device pixels
  but not the running animations, so their pivots stayed in CSS pixels: every turning box swung about a point
  pulled toward the page's corner (the stress sample streaked across the window). The browser and the unthreaded
  host scaled them already.
- A `translate()` in `@keyframes` is drawn at the display's scale too, on the GPU and the CPU alike; before, it moved
  by CSS pixels on a scaled display. `Track` has a `scale`, applied to the keyframes as they're read, so they stay
  shared rather than copied each frame.

## 0.67.1 — Native samples

- `sprig view im.rs`, `widgets.rs` and `both.rs` run the samples built from Rust in a real window, as an app runs
  them: the page and the app on a thread of their own, drawn on another. Before, they ran only in the browser's
  playground, held to its frame rate. `sprig_host::run_app` (`sprig::window::run_app`) runs any such app: it's
  made on the page's thread and builds before each update.
- `--fps` (`Options::show_fps`) shows frames a second and the mean and longest frame times in the window's title.
  `--no-vsync` (`Options::vsync` off) draws as fast as frames go, to see how fast Sprig is.
- VS Code tasks in `.vscode/tasks.json` run the samples in release builds: "Sprig: run a sample" picks one, capped
  at the display's refresh or uncapped, and there are tasks for immediate mode, the widgets, both together, drag
  and drop, and the stress page uncapped.

## 0.67.0 — Drag and drop

- Drag and drop, one system for elements dragged on the page and the system's drags coming over the window (files
  from the desktop, text or a link from another program). `draggable="true"` lets the mouse or a pen drag an
  element once it moves 4 px; it follows the pointer, painted alone, and goes back when the drag ends. It carries
  an item of kind `drag-type` with value `drag-value` (its `id` when left out). `dropzone="files image/*"`,
  `dropzone="task"` and the like make an element a drop target for what its list names: `files`, `text`, `url`,
  a MIME type, an extension or a `drag-type`.
- `:dragging`, `:drop` (`:drop(valid)`) and `:drop(active)` style the element dragged, every target that takes
  it, and the one it would land on.
- The event log has `DragStart`, `DragEnter`, `DragLeave`, `Drop { x, y }` and `DragEnd { dropped }`. A drop
  answers `KeyOutcome::Dropped(target)`, and `Document::dropped(user)` has what landed until the next update.
- `Document::drag(user)` inspects a drag before it lands: where it came from (`DragSource::External` or an
  element), what it carries (`DragData`: `DragItem`s with a `DragKind`, MIME type, file name and path, text or
  value), where it is and what it's over. `set_drag_data` changes what an element's drag carries, and
  `cancel_drag` calls one off, as Escape and losing the keyboard do.
- Hosts send the system's drag as `Input::DragEnter`, `DragOver`, `DragLeave` and `Drop`; the response's `taken`
  says whether a target there takes it, for the cursor. The window passes winit's file drags in. winit 0.30 doesn't
  say where they are, so it uses where the pointer was last seen and tells a drop at the first move after it. The
  playground passes the browser's drags in. From C it's `sprig_document_drag` with `SprigDragItem`s,
  `sprig_document_dropped_count` and `sprig_document_dropped_item`, and `SPRIG_OUTCOME_DROPPED`.
- `examples/drag.html`, in the playground's menu too: a board of tasks to drag between columns, and a target for
  images from the desktop.

## 0.66.1 — Sliders move without style text; fields in moved windows

- A text field in a window placed with a translate (every immediate-mode window), or scaled or turned, works where
  it's seen. Before, the on-screen keyboard opened next to where the field would be without the transform, a click
  put the caret by the wrong character, and a host's input method box was off by the same amount. A click is now
  taken back through the transforms, as hit testing takes it. `Document::drawn_rect(node)` is an element's box
  moved by the transforms it's drawn through, its own and its ancestors'. `element_rect` still leaves transforms
  out.
- On WebGPU in a browser, the GPU renderer stages its uploads in two buffers the queue writes into, taking turns.
  Before, it used a staging belt, whose mapped chunks come back only after a round trip to the browser's GPU
  process. Every frame the clock moves writes something, and when no chunk was back yet, that meant a new mapped
  buffer. Native builds keep the belt.

- `Document::set_offset(node, Some(Translate::percent(40.0, 0.0)))` moves a box by pixels and percentages of its own
  size, as CSS's `translate` would, painted alone: no style text, no parsing, no restyle. `Translate::px` is
  `set_translate`'s pixels, and `Document::offset` reads either back.
- Sliders' and progress bars' fills, in immediate mode and the widgets, move this way. Before, each value change
  wrote `style="transform: translateX(..%)"`, parsed and restyled again.
- `set_translate` no longer searches the frame's moved boxes for the one it moves: they're sorted and deduplicated
  once at the update, so moving many boxes a frame (a virtual list's rows) costs each the same.

## 0.66.0 — Every front end reads every event

- The event log is no longer drained: `Document::events()` lists what input did since the last update, the same
  for every reader, and each update starts the next frame's list. Immediate mode, the widgets and the app's own code
  on one page each see every click; before, the first to drain took them all. `Document::animation_events()`
  lists where animations got to in the last update, until the next. `drain_events` and `drain_animation_events`
  are gone.
- `EventCursor` is where a reader got to: one that runs more than once a frame reads each event once with
  `cursor.read(&doc)`. Immediate mode and the widgets keep one each. It's plain data, so it goes wherever its
  document goes.
- A new playground sample, `both.rs`, puts both on one page: a game menu built once with `ui!`, under an
  immediate-mode debug overlay that shows what each costs a frame (immediate mode's widgets built, the menu's
  bindings run, none in a quiet frame) and writes the menu's volume from its own slider.

## 0.65.5 — Nodes built without markup; a lighter playground frame

- `Document::create_element(parent, before, tag, attrs)` and `Document::create_text(parent, before, text)` build
  the page without markup: nothing is parsed, and what's made draws as the same markup would, ids and classes
  read, an `input` a field. The widgets' text and block anchors and the components' `body` are made with them.
- Marking a node to restyle when it's already marked is a lookup, not a search through the marked ones, which made
  a frame that changed many widgets quadratic in them.
- The playground did page work on every frame that only needed doing when something changed: it rebuilt the
  problems list and the editor's marks, rewrote the status line, and asked the page for its diagnostics as text.
  Now the page sends its diagnostics only when they differ from the last ones sent (`null` otherwise), the list
  and marks are rebuilt only then, the canvas is resized only when its size changes, and the status line updates
  four times a second. The status line also shows the frame rate the browser is drawing at.
- `Document` is checked to be `Send` as Sprig compiles, so a page can always move to a thread of its own.
- The design notes open the roadmap with "one core, equal front ends": typed node building, typed transforms
  and classes, see-through pages by default, events every front end reads, and the rest, ahead of new
  milestones, with the rules handles keep to across threads.

## 0.65.4 — Style sheets written in Rust; widgets are calls

- `sprig::css!` (with the `components` feature, which `im` and `widgets` bring) is a style sheet written as CSS
  in Rust, with Rust comments, giving its text for `Document::set_stylesheet`. It's parsed as it compiles, and
  what Sprig would leave out at run time (an unknown property, a value it can't read, a refused selector,
  `!important`) is a compile error on the token it starts at, with the fix when Sprig knows one. Where Rust
  can't read CSS as tokens, write it with a space: `2 em` for `2em`, `# "3ecf8e"` for `#3ecf8e`; or pass one
  string, which is checked as it is.
- The quest board sample styles itself with it.
- In `ui!`, a widget is always written as a call, `separator()`, `row() { .. }`, so widgets read apart from plain
  elements (`div.quest { .. }`) and editors color them as calls. A widget without its parentheses is a compile
  error that says how to write it.

## 0.65.3 — A click while typing goes through

- In the playground, clicking a button while typing in a text field pressed nothing: the hidden text box that
  takes the keyboard was hidden as the field let go of focus, the browser handed focus to the page, and the page
  read that as leaving the canvas, letting go of the press. The canvas now takes the keyboard back before the
  text box hides, and focus moving nowhere is checked once the browser settles it.

## 0.65.2 — Splices restyle siblings, not their subtrees

- When the selectors that test a child's place among its siblings test it only of the element they style
  (`li:nth-child(odd)`, `p:last-child`, not `li:first-child span`), adding, removing or moving a child matches
  just its siblings again, and restyles what's in them only for what they inherit, instead of matching the
  parent's whole subtree again.

## 0.65.1 — `:nth-child` in linear time

- Matching `:nth-child()` and its family remembers positions over a cascade: each sibling's is the one before's
  plus one, and counting from the end takes the parent's count once. Striping a list of n rows walked n²/2
  siblings; it now walks n.

## 0.65.0 — UIs without markup, `:nth-child`, and the Rust behind the playground

- Immediate mode and retained widgets need no markup: `Document::new()` is an empty page, and
  `sprig::im::Context::new(&mut doc)` and `sprig::widgets::Ui::new(&mut doc)` make the UI the whole page, on its
  `<body>` (made if a page has none), which the theme fills the view with in its colors. `ui.at(x, y)` places an
  immediate-mode window where it starts out, instead of in the cascade. `Document::body()` finds the body.
- `:nth-child(an+b)`, `:nth-last-child()`, `:nth-of-type()`, `:nth-last-of-type()`, `:first-of-type`,
  `:last-of-type` and `:only-of-type`, with `odd`, `even`, `3`, `2n+1` and `-n+3` (not the `of S` form). A child
  coming, going or moving restyles its parent's subtree, as `:first-child` did, and only while some rule uses one.
- Spinners is back to 0.59's speed: a path mask drawn again (as an animation's are, frame after frame) is found
  inline where paths are drawn, and only a miss goes through the atlas's evict-and-retry path, which 0.60 had
  put in front of every lookup.
- An effect or engine-drawn element on a page taller than the GPU target no longer sets a scissor past the
  target's edge (a wgpu validation error).

- The playground shows the Rust behind a sample in read-only tabs over the markup, highlighted: the effects page
  shows the source of each effect it names, and the menu groups the samples into pages built from Rust, effects
  and plain pages. An address like `#effects.html/orbit.rs` opens a sample at a tab.
- Two samples are Rust apps with no markup that run in the web playground every frame: an immediate-mode
  party, settings and performance panel (`examples/rust/im_demo.rs`, with `sprig::im`), and a quest board built
  once with the `ui!` macro that follows its values and brings its own style sheet from Rust
  (`examples/rust/widgets_demo.rs`, with `sprig::widgets`). Click, type and drag their windows. The local server
  draws them as a still.
- Two more effects, each under a hundred lines of `Fx` calls: `orbit`, comets circling an element with fading
  tails, and `sparkle`, stars twinkling in and out (`examples/rust/`). The effects page shows each under its own
  heading, with hovers that ease their custom properties.

## 0.64.0 — Background images

- `background-image: url(tile.png)` (and `background`) draws an image as a background layer, among gradients in
  any number of layers. `background-size: auto` is the image's own size, one length keeps its shape, and `cover`
  and `contain` scale it to the padding box; `background-position` and `background-repeat` (`repeat-x`,
  `no-repeat`, `round`) place and tile it, and `image-rendering: pixelated` applies.
- An image is found by its address for an `img`'s `src` and a background's `url()` alike: `Document::load_image`,
  `set_image` and `remove_image` (and the C API's) change both, and the next update repaints just the boxes that
  show it. `Document::load_images` loads what the style sheets and inline styles name too, whether a rule matches
  yet or not, so a hover's image is ready before the hover.
- The tokenizer reads an unquoted `url(...)` as one token, as CSS does, so `url(icons/a.png)` and `url(1x.png)`
  parse; `fill`, `mask` and `clip-path` take it as before.

## 0.63.0 — Embedding from C

- `sprig-capi` embeds Sprig in C, C++ or anything that calls C: a static and a shared library, and a header,
  `crates/sprig-capi/include/sprig.h`, generated from the crate's own source (`cargo run -p sprig-capi-gen`; CI
  fails when it's stale). Its 67 functions make and update documents (from HTML or a file, style sheets, the
  clock, element edits, values, diagnostics, the CPU renderer), take every kind of input (pointers, the wheel,
  keys, text, gamepads, users) and answer with what it did, and drive the render core: `sprig_core_update` does only
  the work a document's change needs (nothing, a patch, a splice or a full build), and the backend copies the
  writes and draws the passes.
- The backend contract is written out in the header: every buffer, record (with its size asserted in C and Rust),
  binding, vertex location, instance kind and flag, and the four steps a backend takes each frame. A test reads
  the shaders and checks every number against them.
- Images reach C too: `sprig_document_load_image` decodes a file's bytes, `sprig_document_set_image_rgba` takes
  pixels the host has, and the core's `sprig_core_image_writes`, `sprig_core_image_atlas_size`,
  `sprig_core_set_image_atlas_budget` and `sprig_core_image_atlas_stats` fill the image atlas at binding 6.
- Every call checks its pointers and strings, catches panics (the handle a panic left is refused after, with
  `SPRIG_ERROR_STATE`), and reports why it failed through `sprig_last_error`. `unsafe` is allowed in this crate
  alone, each block with its reason.
- `examples/c/main.c` is a complete backend in plain C99: it drives a page through hover, a click, typing,
  scrolling and a scale change, draws each frame on the CPU from the core's records, and checks it against
  Sprig's CPU renderer. A new CI job builds it with gcc and clang and runs it.
- `README.md` says how: link the library, make a document and a core, update both each frame, draw.

## 0.62.0 — Layout conformance

- Conformance passes 6472 of its 6800 Chrome-measured cases, up from 5838, with none going down: block +66, flex
  +256, grid +276, block-in-grid +16, float +12, and a few elsewhere.
- `flex-wrap: balance` (`wrap balance`, `wrap-reverse balance`, in either order, through `flex-flow` too) shares a
  wrapping container's items out so its longest line is as short as it can be, and `flex-line-count: <integer>`
  asks for at least that many lines, dividing a definite cross size between them.
- `flex-basis: content`, alone or in the `flex` shorthand, sizes an item from its content, ignoring its width or
  height.
- `self-start` and `self-end` in `align-self`, `align-items`, `justify-self` and `justify-items` follow the item's
  own `direction`: a right-to-left item in a left-to-right container aligns to its right edge. They used to be read
  as `start` and `end`.
- A percentage height inside a box whose height comes from its content (a flex item that isn't stretched, an
  absolutely positioned or keyword-sized box) acts as `auto`, as browsers do.
- Zero-width spaces break words for min-content widths, so text that breaks only at them shrinks to its widest
  word.

## 0.61.0 — Images

- `<img src="...">` draws images. A new crate, `sprig-image`, decodes PNG, QOI, BMP, TGA, DDS and KTX2 files (told
  apart by their first bytes), the last two with their block-compressed BC1–BC5 and BC7 textures and their own mip
  levels. An `Image` is shared as an `Arc`; each mip level is made the first time something draws at that size
  (decoded from its blocks, or halved from the level above) as premultiplied, sRGB-encoded RGBA8, so an image drawn
  small never decodes its full size.
- An `img` is sized by its `width` and `height` attributes, then its CSS size, then the image's own, keeping the
  image's shape when only one side is given; with no image yet it's empty. `object-fit` (`fill`, `contain`,
  `cover`, `none`, `scale-down`), `object-position`, `border-radius` and `image-rendering` (`pixelated` and
  `crisp-edges` sample the nearest texel) work. It's a block for now, not inline.
- `Document::open` loads the images a page names, from beside it, and says which it couldn't (`missing-image`).
  A host gives its own with `Document::load_image(src, bytes)` or `set_image(src, Arc<Image>)`, and takes one
  back with `remove_image`; changing an `img`'s `src` shows what's loaded under the new one.
- The CPU renderer and the GPU draw the same pixels: bilinear sampling, or the nearest texel when an image is
  drawn pixelated and not shrunk. On the GPU, images go into an atlas of their own (RGBA8, binding 6 of the
  shader), packed in 256-texel pages as glyphs are, each level once however many boxes draw it. Its texture is made
  only once a page draws an image. It grows to a budget, `RenderCore::set_image_atlas_budget` (also on `Renderer`,
  and `Options::image_atlas_budget` for a window), 64 MiB to begin with; there, a full build lets go of the least
  recently used pages it doesn't draw from. A level bigger than the whole atlas draws from a smaller one.
- A backend copies `RenderCore::image_writes()` into its image atlas (`image_atlas_size()` on a side) as it does
  `atlas_writes()`; each borrows the image's own pixels, so nothing is copied on the way.
- The glyph atlas and the image atlas share one page packer.

## 0.60.0 — Atlas budget and eviction

- The atlas of glyph and path masks is held to a budget: `RenderCore::set_atlas_budget(bytes)` (and
  `Renderer::set_atlas_budget`, and `Options::atlas_budget` for a window), `ATLAS_BUDGET` = 16 MiB to begin with,
  a 4096-texel texture. It used to double whenever it was half full, up to the device's largest texture (256 MiB on
  many GPUs), and empty itself whole when full.
- The atlas is made of 256-texel pages. Masks are packed on shelves within a page; one bigger than a page takes a
  block of them. Glyphs and an animation's paths keep to pages of their own.
- At its budget, a build that runs out of room stamps the pages holding everything it has drawn so far, lets go of
  the least recently stamped of the rest until a quarter of the pages are free, and carries on. Nothing on screen
  is rasterized again; a mask that went is rasterized when something draws it later. Below the budget the atlas
  still grows, letting go only of an animation's old pages. Emptying it whole is the last resort, for a frame
  whose own masks don't fit.
- `RenderCore::atlas_stats` (and `Renderer::atlas_stats`) give its size, limit, pages in use, masks, pages let go
  of and times emptied, for a project to tune its budget by.
- The faces' glyph tables (a CPU-side cache of the atlas's slots) start again past 256 faces, so a page that zooms
  through many font sizes doesn't keep a table for each.
- A backend may now see a mask written over one the core let go of: its texel of padding isn't written, so nothing
  may sample past a mask's own texels (Sprig's shader doesn't).

## 0.59.2 — Exact edge coverage

- Rounded rectangles' edges are anti-aliased with the exact area of the pixel inside a straight edge, on the CPU
  and the GPU alike, rather than a one-pixel ramp along the distance to it. Edges at an angle (a rotated card) get
  what a box filter gives them; level edges are as before. Through a transform, the edge's distance and
  direction are taken into device pixels with the inverse matrix, not scaled by one factor.
- The bench draws frames that only move the clock: the `effects` scene measured idle frames until now.

## 0.59.1 — Faster effect strokes

- Effect strokes cost less to make each frame. `Fx` measures a polyline's segments once (twice only for a
  gradient) and with a square root rather than `hypot`. It packs a stroke of one color once. It rounds colors
  without calling into libm. Lightning, which strokes every bolt three times a frame, spent most of its time
  there in the `effects` bench scene's profile.

## 0.59.0 — Effect inputs transition

- An effect's inputs transition like any animatable property: `transition: --lightning-reach 0.6s ease-out`
  (`transition-property` takes custom property names, case kept, and `all` covers them) eases a number or length
  from where it was to the value its custom property has now, and mixes a color premultiplied. The effect's
  params type them, so no `@property` is needed. Going back partway takes as long as it took to get there, as CSS
  has it, and delays, steps and overshooting curves work as for other properties.
- A running transition of an input is a `sprig_fx::effect::Ramp` on the element's `Call` (`Call::ramped`,
  `Call::with_inputs_at`): the effect is drawn each frame with that moment's values, so frames in between change
  nothing but the time, on the CPU and the GPU alike. Its reach covers both ends. `Media::ramps` keeps those
  running.
- The GPU renderer patches an effect whose inputs changed (set live, or a transition starting or ending) in place,
  where it used to build the page again.
- `examples/effects.html` fades a card's lightning in on hover and swells another's with an overshooting curve.
  The bench has an `effects` scene (Sprig only, run by key): 48 cards with lightning, rows warming up in turn.

## 0.58.0 — Registered effects

- Effects are registered, not built in: `Document::register_effect(name, effect)` (or `set_effects` with a whole
  `sprig_fx::effect::Effects`) and a page names one in CSS, `effect: <name>` (a list draws several), to draw it
  around the element every frame at the document's time. An `Effect` declares its inputs (`Param::number`,
  `length`, `color`), says how far past the border box it reaches, and paints a frame into an `Fx` from the box,
  the time, a seed of the element's own and its inputs, keeping no state, so every renderer draws the same frame.
- Inputs are custom properties, `--<name>-<input>`: they cascade and inherit, so a class, `:hover` or an inline
  style changes them live; lengths take any unit, colors `currentcolor`; one the page leaves out, or sets to
  something it can't read, takes its default. `lightning::Lightning` is lightning as such an effect (color,
  core, arcs, strikes, rate, reach, span, aura, width, glow, brightness).
- Both renderers draw effects. The CPU renderer redraws only effects when only the clock moved; the GPU renderer
  makes their shapes each frame into a buffer of their own (`Buffer::Effects`, `Buffer::EffectGlobals`,
  `PassItem::Effect`, `RenderCore::effect_place`) and draws them with `sprig_fx::SHADER` between its own
  instances, in order. Effects move with patches and transforms without a new build, are clipped to their clip's
  bounds, and fade with the opacities around them. `Document::is_animating` is true while the page draws one.
- `sprig::fx` is always in: the `fx` feature does nothing now. The playground, `sprig render` and `sprig view`
  register lightning, and the playground has `effects.html`.

## 0.57.0 — Effects

- New: `sprig-fx`, the `fx` feature of `sprig` (`sprig::fx`): vector effects drawn by the thousand. Lines,
  polylines (round joins that cover each pixel once, so translucent ones don't darken at their corners, and
  widths that change along them), discs, rings, arcs, pies and rounded rectangles, filled or outlined, are each
  one GPU instance whose shader works out its coverage: no tessellation, no path rasterizing, nothing cached.
  Strokes take round, butt or square caps, dashes, gradients along their length, glow, additive light and a
  softer edge; lines thinner than a pixel fade instead of breaking up.
- `FxRenderer` (feature `wgpu` of `sprig-fx`, on with `sprig`'s `wgpu`) draws them into a canvas's target from
  `capture_with` and `render_with`, or into a pass of your own; `sprig_fx::cpu::render` draws them on the CPU,
  the reference the GPU's are tested against (within 3 of 255 on every kind of shape).
- `lightning::bolt` and `lightning::crackle`: lightning between two points, and around an element, as a game
  draws its particles but kept nowhere. Each frame is a function of the time, so it's built afresh each frame: arcs
  that crawl along the outline, bowing out, bolts that strike out with forks, sparks where they touch, and an
  outline that glows, charged and flickering. `cargo run -p sprig-fx --features wgpu --example lightning`
  draws it around a button.
- Playground: a long press on the drawing is the page's, as in a game or an app: no text selection, callout or
  context menu from the browser. If Sprig panics, the playground names the panic (what, and where) in the
  status and the problems list and loads Sprig again, rather than freezing with every animation stopped. A frame
  the canvas can't take is skipped rather than stopping the drawing; only a second of them in a row is an error.

## 0.56.0 — Reflector

- New: `sprig-reflector`, the `reflector` feature of `sprig` (`sprig::reflector`): Sprig's inspector. `outline`
  lists a page's elements in order with their depth and a label (`h1#title “Hello”`), `details` gives one
  element's selector, where it's drawn, its attributes, the computed style that matters most and its text, and
  `problems` lists the page's diagnostics.
- `Reflector` shows them in a panel built with the widgets, in a document of its own, so inspecting changes nothing
  of the page: an outline to pick from, by click, keyboard or gamepad, a Pick button for pointing at the page
  instead, the picked element's details and the page's problems. `Reflector::highlight` is where the host
  outlines the picked element over the page, and an element removed from the page is let go.
- `ui!`: a tag that's also a widget's name (`button`, `label`, `progress`) is the plain element when a class
  follows it, so `button.line { .. }` is a `<button>` and `button("Go")` stays the widget.

## 0.55.1 — Safe alignment

- `justify-content`, `align-content`, `align-items`, `align-self`, `justify-items`, `justify-self` and the
  `place-` shorthands take `safe` and `unsafe` before a positional keyword: `justify-content: safe end` puts a
  row whose items overflow it at its start instead of past its left edge, where it couldn't be scrolled to.
  `unsafe` keeps the alignment however much overflows; with neither, an absolutely positioned box is kept inside
  its containing block when it fits.
- In a right-to-left flex row whose only content is text (a button's label, say), the text now starts at the
  right edge, as the row's items do.
- 36 more of the browser layout tests pass: the `safe` and `unsafe` cases.

## 0.55.0 — Right to left

- `direction: rtl` lays a box out right to left: flex rows run from the right edge, grid columns count from the
  right, and `start`, `end`, `flex-start` and `flex-end` mirror. `direction` is inherited, and the `dir="rtl"` and
  `dir="ltr"` attributes set it, as in a browser.
- Text inside an RTL box aligns to the right by default, and `text-align: start` and `end` follow the direction.
  Glyphs within a line are still set left to right: there is no bidi reordering yet.
- `text-align` takes `-webkit-left`, `-webkit-right` and `-webkit-center` (and the `-moz-` spellings), which also
  align block children, not just text, as in a browser.
- About 2000 more of the browser layout tests pass: the right-to-left copies of the flex, grid and block cases now
  pass as often as the left-to-right ones.

## 0.54.0 — Retained widgets

- New: `sprig-widgets`, the `widgets` feature of `sprig` (`sprig::widgets`): a tree of widgets built once, whose
  text, state and structure follow `Var`s. `Ui::mount` puts it on an element; its methods build buttons,
  checkboxes, radio buttons, sliders, progress bars, text fields, windows that drag by their title, collapsing
  sections, tree nodes, plots, rows, groups, grids and plain elements, all of them `sprig-components`, so they
  look like immediate mode's. `Ui::update`, once a frame before the page's update, handles the input and changes
  only what follows a value written since: a frame where nothing was written runs nothing.
- `Ui::show_if` builds part of the tree while a condition holds, and `Ui::each` builds a row per item of a list,
  keyed, so a reordered list moves its rows and keeps their elements and state. What a part built (elements,
  bindings, handlers and parts of its own) goes with it.
- Events bubble: `Ui::on` puts a handler on an element, and an event goes from the element it happened to up the
  tree until a handler returns `Reply::Handled`. A button's click and a slider's drag are handlers like any other.
- The `ui!` macro writes the tree as markup-like Rust: widgets, plain elements with classes, static and bound
  attributes and classes that come and go (`div.card(id = "hp", class:low = hp.get() < 20)`), text, `if`, keyed
  `for` and handlers after `=>`, cloning the values each closure reads into it. An unknown widget or element
  (with the nearest name), the wrong number of arguments, children for what holds none and `on...` attributes
  are compile errors where they're written.
- Fixed: a two-way text field binding (`Bindings::input`) given to `Bindings::remove` kept writing what was typed
  to its value.

## 0.53.0 — Components

- New: `sprig-components`, the `components` feature of `sprig` (`sprig::components`): Sprig's components (a
  button, a checkbox, a radio button, a slider, a progress bar, a text field, a window, a collapsing section, a
  tree node, a plot, rows, groups and grids), each its markup and where its parts are, and `THEME`, the default
  theme that styles them. A page that writes the same markup by hand looks the same as immediate mode's widgets.
- `components::Kit` parses their templates into a page once, puts copies in (`Kit::insert`) and finds their parts:
  the text node of a label, the element children go in, a slider's fill and knob. Components of your own get
  their templates parsed the first time they're put in.
- Breaking: immediate mode's widgets are built from these components, so their classes are `sp-` instead of
  `im-` (`sp-button`, `sp-window`, `sp-root`), the theme's colors are `--sp-accent` and the rest instead of
  `--im-`, and the theme's style sheet is named `sprig-components` instead of `sprig-im`. `sprig_im::THEME` is
  still there, the same sheet. The `im` feature turns `components` on.

## 0.52.0 — Data binding

- New: `sprig-bind`, the `bind` feature of `sprig` (`sprig::bind`): data binding for any page, markup written by
  hand included. A `Var<T>` is a value that knows who reads it, and a binding is a closure that keeps a node's
  text (`Bindings::text`, `text_with`), a class (`class`), an attribute (`attr`) or a field's value (`value`) what
  it returns. A binding depends on whatever values it read the last time it ran, so one that reads one value or
  another follows the right one.
- Writes only mark bindings. `Bindings::flush`, once a frame before the update, runs those marked, each once
  however many of its values changed, through the document's own setters. A frame where nothing was written runs
  no closures and the update is `Damage::None`.
- `Bindings::input` binds a text field both ways: give `Bindings::take_events` the document's events and what's
  typed is written to the value. `Bindings::effect` runs any code of yours when what it read changes. The `bind!`
  macro clones the values a closure reads into it.

## 0.51.0 — Your own clipboard in the window

- The window's system clipboard is now a default feature, `system-clipboard`, of `sprig-host` and of `sprig-ui`.
  Turn it off and arboard isn't compiled: the window keeps a clipboard of its own.
- New: `window::Options::clipboard` takes a clipboard of your own (an engine's, an app framework's, a test's),
  any `Clipboard` wrapped in a `window::SharedClipboard`. Clones share one clipboard, so the host can keep one to
  read what the page copied. `sprig_host::Clipboard` is re-exported.
- Breaking: `window::Options` is no longer `Copy` (it's still `Clone`), now that it can hold a clipboard.

## 0.50.0 — Named grid areas

- Grid lines can be named: `grid-template-columns: [full-start] 1fr [main-start] 60ch [main-end] 1fr [full-end]`,
  inside `repeat()` too. Items are placed by name (`grid-column: main-start / main-end`), by the nth line of a
  name (`2 col`, `-1 col`), or by spanning to a name (`span col`).
- `grid-template-areas` lays a grid out as named areas, one string per row (`"head head" "side main"`, `.` for an
  empty cell), and `grid-area: side` places an item in one. Each area also names its edge lines (`side-start`,
  `side-end`). A template whose areas aren't rectangles is invalid and reported, as in a browser.
- `grid-template` sets the rows, the columns and the areas together: `none`, `<rows> / <columns>`, or the area
  strings, each with its row's height and line names, then `/ <columns>`.
- `grid-row` and `grid-column` given just a name use it for both ends, as `grid-area` does, so `grid-row: side`
  covers the side area's rows.
- 11 more of the browser layout tests pass: the named line, named span and named area cases.

## 0.49.0 — Shared inline styles

- Faster: elements with equal `style` attributes now share one computed style, as elements matching the same
  rules already did. A page built from inline styles starts about 2.6 times faster (a dashboard of them:
  36 ms to 14 ms) with a fifth of the allocations. Elements without a `style` attribute find their shared
  style as quickly as before.
- Restyling no longer copies a whole computed style for each element it visits: a new style waits in the
  cascade's scratch until it's stored. On some processors that copy had made Restyle about a third slower.
- The playground's status line holds still: timings are fixed width to two decimals and smoothed by a Kalman
  filter, a hitch count stands beside them, and the page's input and animation events moved to its tooltip.
- Bench: a new Sprig-only scene, Inline startup (`--scene inline-startup`), builds the dashboard with every
  style in a `style` attribute. Compare and Profile name the runner's processor in their summaries.

## 0.48.1 — Smaller scroll chunks

- Scroll containers cull in 32 pixel chunks instead of 128, so a list scrolled steadily moves a row or two into
  the drawn window each frame instead of several rows every few frames. The slowest frames of a long scrolled
  list are about a third shorter.
- A scroll container's window reaches 32 pixels past its scrollport instead of 128. A child is drawn only when
  something it draws reaches that window, as before.

## 0.48.0 — Splices on the GPU

- Faster: when a scroll container's window slides into another chunk, the GPU renderer now splices instead of building every instance again. `Document::update` returns the new `Damage::Splice`, which lists the commands cut, the commands added and the commands changed in place. The renderer takes the cut rows out of the draw order, builds only the rows that came, appends them, and uploads only what it appended. A chunk crossing now costs as much as the rows that moved, not the whole list. Rows wrapped in their own transforms splice too.
- What splices leave behind is compacted by a full build once it outgrows what's drawn, or 4096 instances. A row that came in holding a clip, a layer or a canvas is still built whole.
- New: `Renderer::splice` (and `RenderCore::splice`), and `DisplayList::splice_scaled`, which applies a splice to your scaled copy of the list. Frame deltas carry splices to a renderer on another thread, and `Mirror` applies them. `sprig-host` and `sprig-web` use splices on their own.
- Breaking: `Damage` has a new variant. A host that matches on it should handle `Damage::Splice` with `splice_scaled` and `splice`, or treat it as `Damage::Full`. `Document::give_back_damage` returns any of a damage's buffers.

## 0.47.0 — No built-in find and replace

- Removed: `Document::delete`, `find`, `replace_next`, `replace_all` and `FindOptions`, added in 0.46.0. An app's Find and Replace are its own to build, on `Document::select`, `selection`, `value` and `insert_text`. Copy, cut, paste and select all stay.

## 0.46.0 — Find, replace and the system clipboard

- `Document::find` finds text and selects the match, for an app's Find. It searches after the user's selection and wraps past the end. In the field being edited it searches the field; otherwise it searches the text on the page the user can select, and scrolls its scroll containers to show it. `FindOptions` searches backwards and matches case. It returns the element the match is in, for a host that scrolls the page itself.
- `Document::replace_next` replaces the selected match in a field and selects the next one. `replace_all` replaces every match and returns how many. Password fields are never searched.
- `Document::delete` deletes the selection in a field, for an Edit menu's Delete.
- `sprig view` copies and pastes through the system clipboard, so text moves between a page and other programs. Where there's no system clipboard, it keeps one of its own.
- Isolated layers have a memory cap. Once a frame's `isolation: isolate` layers and masks use the budget (32 million texels, 128 MiB, by default), later isolated layers fade each thing they draw, as plain `opacity` does. A page with many isolated layers in motion can no longer run the GPU out of memory. `RenderCore::set_layer_budget` (or `Renderer::set_layer_budget`) changes the cap.

## 0.45.3 — Cuts merged

- Faster: cutting children out of the list merges cuts that meet into one first. A slide's rows leave from one end, one after another, so moving every command place after them now searches one or two cuts, not one per row.

## 0.45.2 — Runs found past a slide

- Faster: a full GPU build moves a glyph run that only moved from the instances it was drawn with last time, even when commands before it were taken out of the list or put into it, as a sliding scroll container's rows are. It looks for the run's last record near where the last run it found was, instead of only at the same command index, so after a slide no run has to look up each of its glyphs again.

## 0.45.1 — Smaller chunks

- Changed: a scroll container's culling chunk is now 128 pixels, rather than half the scrollport. Crossing into a chunk draws only the children that came into it (since 0.44.2), so a smaller chunk means fewer children drawn per crossing, and shorter frames when it happens. The 10,000-row Scrolling scene's slowest frames (p99) drop by about half.
- Faster: cutting children out of the list finds how many commands went before each place by a binary search over running totals, rather than by summing over every cut.

## 0.45.0 — Cheap opacity and a pluggable clipboard

- `opacity` now multiplies the alpha of everything an element draws, nested ones multiplied together, instead of drawing the element into an offscreen layer. A thousand fading elements cost about what a thousand elements cost, and animating opacity still runs on the GPU from the clock. The difference from a browser: parts that overlap inside a translucent element show through each other.
- `isolation: isolate` gets the browser's behavior back for an element: its `opacity` draws it and its contents into one layer and fades that. Use it where overlapping parts must fade as one, such as a card being cross-faded. SVG groups (`<g opacity>`) work the same way. A color's own alpha, as in `rgb(0 0 0 / 50%)`, works as before and needs neither.
- The animation stress page no longer stalls on load or runs out of GPU memory. Each of its 4800 fading, turning tiles used to be a layer the size of the page.
- `Document::set_clipboard` plugs in a clipboard, any type that implements `Clipboard`: the system's, an engine's, or your own. Ctrl+C, Ctrl+X and Ctrl+V (and Shift+Delete, Shift+Insert) then copy to it and paste from it with no other host code, in fields and for text selected on the page. Without one, the `Copied`, `Cut` and `Paste` outcomes work as before.
- `Document::copy`, `cut`, `paste` and `select_all` do what those keys do, for an app's Edit menu or context menu. `paste` types the text you give it, such as from a browser's paste event.
- `sprig view` copies and pastes through the new clipboard API, with a clipboard of the window's own that survives a reload.

## 0.44.4 — Drawn in one go

- Faster: the children a slide or splice draws in are now drawn in one go, in the order they go in, and the commands already in the list move once, rather than once per child drawn. The paint index is lent to the builder once rather than per child.

## 0.44.3 — Spans walked

- Fixed: sliding a window, or splicing rows into a list, walked every child of every scroll container once for each child drawn in, as well as the children above it to find where it goes. On the 10,000-row list that made 0.44.2's chunk crossings slower than the rebuilds they replaced. Now only the children of each window's span are walked, since none outside it can be drawn.

## 0.44.2 — Sliding windows

- Scrolling into a chunk that shows other children slides the window along instead of rebuilding the paint. The commands of children that left the view are cut from the display list, and only children that came into view are drawn, each where it goes. On the 10,000-row list this draws about a third as much on the frames that cross a chunk, and those frames set the scene's p99. A child coming into view that holds a scroll container that clips still rebuilds the list, since its window would be new.
- Fixed: when several children were drawn into a list at once (a splice adding rows next to each other), each one pushed back the end of the one drawn before it. A later change that cut those rows could then cut the wrong commands.

## 0.44.1 — Smaller node links

- A node id keeps its generation as a `NonZeroU32`, so an `Option<NodeId>` takes 8 bytes instead of 12. Each DOM node keeps five of them for its links, so it shrinks from 176 to 152 bytes. A page of 10,000 rows parses into 9.3 MB instead of 10.5 MB.

## 0.44.0 — Selectable text

- `user-select` works: `none`, `text`, or `auto` for the parent's value. The user-agent sheet makes the page unselectable, as an app's UI usually is, and its text blocks selectable: `p`, `h1` to `h6`, `li` and `label`. Buttons and fields stay `none`.
- Over selectable text, a mouse or pen drags a selection, a double click selects a word and a triple click the whole paragraph. The cursor shows `text` there. A drag that selects something isn't a click, so a link dragged over isn't followed. A click elsewhere takes the selection away.
- Outside a field, Ctrl+A selects all the selectable text and Ctrl+C copies it: the key's outcome is `Copied` and `Document::copied` has the text, as for a field. `Document::page_selection` reads a user's selection and `Document::clear_page_selection` takes it away.
- Each user has their own selection, drawn under the glyphs in that user's selection color. A selection keeps to its text while the page is laid out again or scrolled. Changing it redraws only the texts whose highlights changed.
- The playground copies text selected on the page to the clipboard.

## 0.43.1 — Feed lists

- `VirtualList::insert` and `VirtualList::remove` add and take away items. The rows showing items after them keep those items and move. When the change is above the view, the list turns which row shows which item, so the rows in view keep theirs. A feed that takes a new item at the top moves every row down by a translate and binds one row.
- The Feed benchmark builds Sprig's feed with a `VirtualList`, with rows only for what's in view, as the other libraries' clippers do.

## 0.43.0 — Moving keyframes

- `@keyframes` can animate `transform` now. A percentage in a stop, as in `translateX(-100%)`, is of the element's own box, and is worked out again when the box changes size. Stops with different functions are blended as matrices, turning the short way round.
- With the event log on, `Document::drain_animation_events` reports where each animation got to since the last update: its start, each new iteration, its end, and its cancel when its name leaves the element's style. Sprig im has `Context::animation_events` for the last frame's. The user agent's own animations, such as the caret's blink, aren't reported.
- Links inside a line of text take the pointer: hovering one shows the hand cursor and its `:hover` style, and clicking it activates it. Before, the pointer was over the paragraph around it. Links are underlined by default, as in a browser.
- `sprig render --time` draws animations at that time. Before, it drew each one at its start.
- The playground has two new samples. Animation shows keyframes and transitions. Stress animates 4,800 tiles with 14,400 animations; turn on Compare with browser to see a browser draw the same page beside it. The status line shows the last animation event.

## 0.42.6 — Docs build

- The API docs build again: 0.42.4 left a link in them that doesn't resolve.

## 0.42.5 — Rows styled alike

- Block layout reads what it needs of a child's style once for a run of children styled the same, such as the rows of a list, and copies it for the rest.

## 0.42.4 — Handed-on texts

- A full layout pass hands each text that stays the same on to the new layout, rather than sharing it again and letting the old layout's copy go. The old layout keeps only where the text was, which is all that comparing the two needs. A list of rows that changes shape each frame no longer touches the shared count of every text in it twice per frame.
- A splice asks the old layout about a box's children only where the old and new children don't line up, and merges the texts of the rows it draws into its sorted list instead of sorting the whole list again.

## 0.42.3 — Reaches kept

- A splice moves a drawn row's reach along with the row when nothing inside it moved relative to it. Before, it worked the reach out again from everything the row draws, as it now does only for rows that changed inside.
- The patch that follows a splice takes the reaches the splice just worked out, rather than working out those of every row it moves again.

## 0.42.2 — Texts that only moved

- A text that only moved, such as one in a row pushed down by a row added above it, now has its glyph runs moved in place. Before, it was shaped and drawn again. Rows whose height isn't a whole number of pixels hit this every time they moved, because a group's corner snaps to the whole pixel and the text inside lands a fraction away from where it was.
- A splice now looks up where each box and text went in a table rather than searching its seams, so matching a long list costs less.

## 0.42.1 — Fewer allocations at startup

- Starting a Sprig im page now takes 20,000 allocations instead of 34,000. Frames after the first allocate what they did before, which for an idle UI is nothing.
- Widgets given classes with `Ui::class` share one copy of each class string, however many widgets have it. A string that no widget has any more is let go of, so classes made up per row don't pile up.
- An element keeps up to six classes in place, with no allocation of its own. Adding a second class used to allocate. The new `sprig_hash::Packed` list does this, and is `sprig_dom::Classes` for elements.
- Sprig im keeps a container's first six widgets in place too. A container that grows past that reuses the memory of lists let go of before making its own.
- Flex and grid layout keep the measurements a box needs past its first three in one list for the whole tree, reused from layout to layout, instead of a box each. `sprig_flow::Cache` takes the tree's `CacheSpill` in `get`, `store` and `clear`.

## 0.42.0 — Spliced rows

- Adding rows to a scroll container or removing them, as a feed does, no longer rebuilds the display list. Paint cuts out the commands of rows that left the window and builds only the rows that came into it. It splices those in where they belong and patches the rows that moved.
- Each row in a scroll window remembers its run of commands, so it can be taken out without walking the rest of the list.
- Anything the splice can't handle falls back to a full build and leaves nothing half-changed. Examples are a clip inside a row, a window nested in another, or a frame that also restyles the root. A test runs feeds, scrolls, mid-list inserts and removals, and a shadow reaching far outside its row, and compares each against a fresh frame.
- The renderer still uploads the whole list after a splice; splicing on the GPU side comes next.

## 0.41.1 — Sorted windows

- A scroll container's children are kept in drawing order with where they reach, so when its window moves into another chunk, only the children near the old and new windows are looked at. Before, every child was walked, which cost the most in long lists.
- A full build that keeps the layout reuses the previous children as they were, updating only the ones near the window.
- A child that draws far outside its place, such as a shadow reaching many rows away, sends its container back to looking at every child until the order holds again. A test checks this against fresh frames.

## 0.41.0 — Keyframes

- `@keyframes` and the `animation` properties: `animation-name`, `-duration`, `-timing-function`, `-delay`, `-iteration-count`, `-direction`, `-fill-mode`, `-play-state`, and the `animation` shorthand. They animate `color`, `background-color`, `border-color` and `opacity` with any number of keyframes, each easing to the next with its own `animation-timing-function`. Animations can repeat forever, alternate, wait out a delay, hold their first or last keyframe, and pause where they are. Keyframe values are worked out per element, so `currentColor`, `em` and `var()` work in them.
- Animations run on the GPU, like transitions: while one plays, nothing is restyled, laid out, painted or uploaded but the clock. The CPU renderer draws the same frames, and the GPU matches it to within rounding.
- An animation that keeps running doesn't count as a change: `Document::update` returns `Damage::None` for a frame where only the clock moved.
- The caret's blink is now one of these animations, and the user agent stylesheet's `sprig-caret-blink` keyframes can be restyled. The caret stays solid while it moves or you type, and starts blinking once it's still, as before. Nothing runs on the CPU to blink it.
- `Document::wakes_at` is gone. Hosts draw every frame, as any UI does; a frame where nothing changed records nothing and uploads nothing. `sprig view` draws at the display's refresh rate instead of waking for the caret, and the playground no longer sets a timer for it.
- A keyframe that sets a property Sprig doesn't animate is a warning naming what does animate. A `@keyframes` rule with no name, or a keyframe selector that isn't `from`, `to` or a percentage, is a warning, and is skipped.

## 0.40.2 — Counters change length in place

- Text that keeps changing length, such as counters, clocks or live numbers, no longer forces a full repaint every few dozen frames. When a patched glyph run outgrows its place it now moves with room to grow by half again. After that its glyphs grow and shrink in place inside that room, so dead glyphs stop piling up until a rebuild. In a table of 1,000 live numbers this removes the full rebuild that came every 31 frames.

## 0.40.1 — Cheaper chunk changes

- Scrolling a long list into another chunk is much cheaper. Rebuilding the paint used to reset index arrays sized to every box and text in the document: about 3 MB of writes for a 10,000-row list. Now it resets only the entries the last build wrote, so the cost follows the rows drawn, not the rows that exist.

## 0.40.0 — Transform transitions

- `transform` transitions. A box can now transition its `transform` the same way it already transitioned colors and opacity: rotations, scales, translations and skews, including to and from `none`, about its `transform-origin`. Lists with the same functions in the same order mix one function at a time, so `rotate(0deg)` to `rotate(720deg)` turns twice. Other pairs mix as matrices taken apart into translate, rotate, skew and scale, and turn the short way. Turning back halfway returns from where it is, as quickly as it came.
- A running transform transition repaints nothing. Each frame, `Renderer::set_time` works out the moving transform once on the CPU and uploads only the 64-byte records it changed. Clips and layers inside a moving box still clip and fade correctly. A box with a mask, clip path or canvas inside is repainted at each frame instead.
- Hit testing follows a moving box: clicks land on where it is drawn at the document's time.
- `RenderCore::uploaded` now also reports what `set_time` wrote.
- The buttons in `examples/input.html` shrink smoothly when pressed.

## 0.39.0 — Immediate mode

- New `sprig-im` crate (the `im` feature of `sprig`): build UI from Rust every frame, as in Dear ImGui, with `ui.button("Save").clicked()`, and get a styled HTML page out of it. Each widget is a plain element with an `im-` class. It's kept between frames and changed only where it changed, so a frame that builds the same UI costs no layout and no upload. Widgets: text, buttons, checkboxes, radio buttons, sliders, progress bars, text fields, separators, space, rows, grids, groups, draggable windows, collapsing sections, tree nodes, line plots, and HTML of your own. Ids come from labels (`##` and `###` work as in Dear ImGui), with `Ui::id` and `Ui::scope` for lists. Duplicate ids are reported with the line that built them. The default dark theme is a stylesheet any page can restyle.
- Templates: `Document::template` parses markup for one element once, and `insert_template` copies it in without parsing again.
- The event log: `Document::set_event_log(true)`, then `drain_events` lists what input did since you last asked. That covers activations, edits, submits, focus changes, presses, drags and releases, each with the user and the node. Code that builds its UI each frame reads input this way.
- The playground draws every frame, as any UI does, and a frame where nothing changed costs next to nothing. The Play button and the Time box are gone: transitions and animations just run, from when the markup loads.
- The bench runs Sprig's immediate mode as a fourth library in every scene.

## 0.38.0 — Scrollbars and fields

- Scroll containers draw scrollbars. They sit over the content, as on phones, so they never take room from it or cause a new layout when content starts to overflow. Each axis with somewhere to scroll gets a rounded thumb sized to the share of the content in view. A mouse or pen drags the thumb, and a press on the lane beside it pages by most of the view. The standard `scrollbar-width` (`auto`, `thin`, `none`) and `scrollbar-color` (thumb, then track) properties style them. Scrolling redraws only the thumb, along with the one transform it already rewrote.
- `overflow-x` and `overflow-y` now compute together the way CSS specifies: a `visible` axis next to one that scrolls also scrolls. A list with `overflow-y: auto` scrolls sideways when a row is too wide.
- Text in an `<input>` is centered top to bottom, as in browsers, whatever the field's height.
- The caret blinks. It shows again whenever it moves or the field is typed into. `Document::wakes_at` returns when the next blink is due, so a host that sleeps while nothing animates still wakes for it. `sprig view` and the playground do this.
- A real keyboard keeps typing while Sprig's on-screen keyboard is open. Its arrows move the caret instead of the on-screen keyboard's focus, Space types a space, Escape closes the keyboard, and Tab moves on. In the playground, keys typed on the page reach the field in on-screen keyboard mode too.

## 0.37.0 — Input

- Every host now passes its input to the page through one call, `Document::input(user, Input)`. The response says whether the page used the event, what it did (activated, edited, focused, copied and so on), how much scrolling went past the page, and any pinch. A game passes on whatever the UI didn't use. [docs/input.md](docs/input.md) shows how to connect an engine.
- Touch: a tap focuses and clicks. Past an 8-pixel slop a drag scrolls, and letting go while moving flings the content until it stops or hits the end. Two fingers pan and pinch. The new `touch-action` property (`auto`, `none`, `pan-x`, `pan-y`, `pinch-zoom`, `manipulation`) keeps a drag or pinch for elements that want it, such as drawing surfaces or virtual sticks.
- Pens: pressure, tilt, twist and the eraser come through to the page. `Document::pointer` and `pointers` read them back.
- Keys use the web's key and code names on any layout. Ctrl+A selects all on a Cyrillic layout too, AltGr types, dead keys wait for their letter, and Command+Left and Right go to the ends of a field. In a field, Ctrl or Alt with the arrows moves by word, and Ctrl+Backspace and Ctrl+Delete delete by word. Page Up, Page Down, Home and End scroll the scroll container under the focus or the pointer.
- Text fields: a double click selects a word, a triple click selects everything, and dragging selects text. Copy, cut and paste work through the host's clipboard; a password is never copied. `Document::text_input` gives the field's box, the caret and the field type, so a host can open a system keyboard or prompt in the right place; `commit_text` returns its value.
- Input methods: a composition shows in the field, underlined, until it's committed or cancelled. The underline is a `sprig-preedit` element that CSS can restyle. The composition stays put when another user types elsewhere in the field. Password fields turn input methods off.
- Gamepads: the d-pad and left stick move the focus, repeating while held. A chooses, B goes back, the bumpers move through the Tab order, the triggers page, and the right stick scrolls. Each controller can be its own user.
- `sprig view` takes touch, touchpad gestures, every mouse button and the system's input method, with the candidate window kept at the caret. It also shows each element's cursor.
- The web playground now handles input: hover, clicks, touch, pens, the wheel, pinches, keys, the browser's input method and on-screen keyboard (through a hidden text box over the field), the clipboard and gamepads. There's a new Input sample, and a Sprig keyboard option to type with Sprig's own on-screen keyboard instead.

## 0.36.3 — Rows kept culled

- Scrolling a long list into a chunk that shows other rows no longer marks every row it doesn't draw again: rows that stay hidden keep the marks they had, and only rows drawn or hidden anew are marked. For a 10,000-row list this was the biggest part of each such frame.

## 0.36.2 — Tighter scroll windows

- Scroll containers draw about half as much beyond their view: from the start of the chunk the scroll offset is in, through one view's height past that chunk's end. A chunk is now half the view, and at least 128 pixels. Redraws of long lists (adding or removing rows, scrolling into a chunk that shows new rows) draw and upload about half as much.

## 0.36.1 — Chunk changes kept cheap

- Scrolling into the next chunk of a scroll container no longer redraws anything unless a child comes into view or leaves it. When one does, the redraw reuses where each child was last known to draw rather than working all of them out again. On the 10,000-row list this removes the occasional slow frame that 0.36.0 brought in.

## 0.36.0 — Culled scroll containers

- Scroll containers draw only the children near their view: the visible area, plus one chunk on each side. A chunk is the size of the visible area, and at least 256 pixels. Shadows, outlines and transforms are taken into account, so nothing that reaches into view is left out. In the Feed scene, the 200-row list now draws about 60 rows and uploads 37 KB a frame instead of 122 KB.
- Scrolling into another chunk draws the list again only when a child comes into view or leaves it, so virtual lists never redraw this way. Changes to children that stay out of view aren't drawn at all.

## 0.35.1 — Fewer allocations

- Structure edits and full redraws allocate less. The renderer keeps its working lists between builds, and its instance buffers no longer shrink and regrow from one frame to the next. In the Feed scene a frame now allocates about 12 times instead of 23.

## 0.35.0 — Edits in place

- Adding, moving and removing elements no longer redoes the whole page. The next update styles only what changed and splices it into the layout it kept, so only the new boxes and the ones holding them are measured again. In the Feed scene a frame now allocates 23 times instead of 110.
- Virtual lists add their rows the same way when the view grows taller.

## 0.34.0 — Structure edits

- Elements can be added, moved and removed from Rust: `insert_html` parses markup into a parent, `insert_clone` copies an element, `move_node` moves one and `remove` takes one away, each refusing bad edits with an `EditError` that says why. Removing an element lets go of the hover, press and focus inside it, along with its fields, keyboards and scroll offsets. For now an edit redoes the whole page at the next update.
- The benchmark has a new scene, Feed: a 200-row list that gains a row at the top and loses one at the bottom every frame.

## 0.33.2 — Layout scratch let go of

- Laying out a container with thousands of children no longer leaves its working memory held for good. Layout keeps its scratch lists between passes, but now lets go of any over 256 KB. The 10,000-row list holds about 3 MB less, and the hover and live-numbers scenes about 0.5 MB less each.

## 0.33.1 — Smaller patch work

- A restyle that changes most of a page holds less: a patch keeps the list of edits it makes in half the room, 380 KB less on the dashboard.

## 0.33.0 — Smaller display lists

- Display list commands are 88 bytes instead of 120, so every page's list takes about a quarter less memory. The dashboard scenes hold 3 to 4% less memory in all, and the 10,000-row list 2.5% less. Restyling and resizing the dashboard are about 2.5% faster.
  - `Cmd::Border` keeps its four colors as `Rgba8`, straight-alpha RGBA8, the form the GPU renderer already drew them in. The CPU renderer now draws borders in exactly the colors the GPU does.
  - A stroke's dash pattern is shared: `Stroke::dash` is an `Option<Arc<Dash>>`, so `Stroke` and `PathStyle` are no longer `Copy`. An animation whose dash lengths don't change makes its pattern once and shares it across every frame.
- `sprig_paint::Rgba8` packs and unpacks a color as the GPU draws it.

## 0.32.1 — CPU redraws only what changed

- `sprig_paint::cpu::Renderer` draws a page again only where it changed. It keeps the last frame, the glyph and path masks and the layer memory between frames. Given the command ranges an update changed, it draws again only the area where those commands were or now are, and leaves the rest of the frame as it was. The result is checked against a fresh draw, pixel for pixel.
- The web playground uses it when the browser has no WebGPU, so a frame where little changes costs little. It also no longer copies the whole frame for each draw.

## 0.32.0 — Shared layer textures

- Layers at the same depth share one texture. Composited layers (opacity, filters, masks) at the same nesting depth are packed side by side into one texture, and each texture is drawn in a single render pass, with a scissor rectangle and offset for each layer. The masks demo page went from 20 render passes to 2.
  - `RenderCore::targets` lists the shared textures' sizes, and each `Pass` gives the `target` it draws into and its `offset` there. A pass with a host canvas still gets a texture of its own.
- A frame of a masked Bodymovin animation allocates less: 108 allocations per frame instead of 412.
  - Animation masks reuse their part lists and paths from frame to frame, instead of building new ones each frame.
  - The wgpu backend stages small atlas writes in the staging memory it keeps for buffer writes, instead of having the queue create a staging buffer for each write. Large writes, like the first frame's, still go straight to the queue, so the staging memory stays at its normal size.
- `sprig_paint::lottie::Scratch::recycle_cmd` takes back the path or clip parts a command holds, for reuse.

## 0.31.0 — Less memory, and masks that don't stall

- Memory is measured. `cargo run --release -- --memory` in `bench/` reports, per scene and library, the heap held at the end of the scene's frames and the most held at once. The bench workflow adds that table to its summary.
- Sprig holds less. A dashboard of 1,500 cards holds 16.7 MB, down from 21.1 MB; a document of 10,000 rows holds 70.9 MB, down from 97.8 MB.
  - Layout reserves a box per element, not per node.
  - A parsed tree gives back the room its first guess made for end tags.
  - The display list and the renderer's instance arrays size themselves from the last build, and give back what a first build's guess left unused.
  - The text engine's cache keeps its shaped paragraphs in a dense list, not in the spare room of a hash map.
  - Layout's box ids are 32-bit.
  - Block layout reserves room for all of a block's items at once, rather than growing the list by doubling.
  - Layout grows its per-block records as blocks need them, rather than reserving one for every other box.
- Animations with masks no longer stall every second or so. A frame of a masked Bodymovin animation used to allocate about 700 KB; now it allocates about 70 KB, and its occasional spikes fell from 7.5 MB to about 10 KB.
  - An animation's path masks have their own shelves in the glyph atlas. When the atlas fills, those masks are dropped and the glyphs stay, instead of the whole atlas being cleared and every glyph rasterized again.
  - Path and clip masks are rasterized into buffers the renderer keeps, rather than into new ones for each mask.
  - The wgpu backend reuses its layer textures for passes of any size up to their own, rather than only for an exact match. Each pass draws within its own corner of the texture, and textures unused for 120 frames are freed.
  - The wgpu backend keeps each masked layer's bind group until its mask texture changes, rather than building it again every frame.
- `sprig_paint::cpu::path_mask_with` and `clip_mask_with` rasterize into a `MaskScratch` that keeps its memory from mask to mask.
- `Tree::elements` counts the live elements, and `Tree::shrink_to_fit` gives back unused node room. `sprig_paint::fit` trims a list's spare room.

## 0.30.1 — Live numbers pass the fastest

- A table of live numbers updates about 7% faster than in 0.30.0. Text whose characters keep changing now holds its own content and paragraph in the layout and is changed in place, with no check of who else holds them. Paint skips checking each glyph's style for a paragraph laid out as one run. The renderer looks up a run's glyph page, and snaps its baseline, only when they change. Text origins are rounded without a branch.
- `TextLayout::content` and `TextLayout::paragraph` are now `Held<T>`: shared (`Held::Shared(Arc<T>)`) or the layout's own (`Held::Own(Box<T>)`). Both deref to the value as before. Compare them with `Held::ptr_eq`, or with `Held::is` against an `Arc`.
- `Paragraph::one_style` says whether every glyph is known to share the first glyph's font, size and style.

## 0.30.0 — The playground on WebGPU

- The published playground runs Sprig the way a game or an app does. It used to start from nothing for every frame: a new WebAssembly instance, the page parsed and laid out again, and every pixel drawn on the CPU, which cost around 200 ms. Now it keeps one page between frames and updates only what changed. A frame of a playing animation moves the clock and uploads only what it repainted, and Sprig's GPU renderer draws it with WebGPU. Where a browser has no WebGPU, the same kept page is drawn on the CPU.
- `sprig-web` is now a wasm-bindgen module for `wasm32-unknown-unknown`, built with WebAssembly SIMD. `sprig playground --export DIR` expects `sprig_web.js` and `sprig_web_bg.wasm` beside its `index.html` (see the README).
- Sprig's shader parenthesizes a comparison it mixed with `&`, which the browser's WebGPU rejected.
- When the same texts change again, with nothing else changed since, layout reuses where it found them last time. A table of live numbers updates about 7% faster than in 0.29.0.
- Changing text in one color now uploads only its instances. The colors are written only when one changed, which cuts the GPU bytes uploaded per frame by about 11%.
- Releases attach no built copies: Sprig is used from source. A release checks its tag, then publishes the changelog section as the notes.

## 0.29.0 — Threads for big batches

- An update can split a big batch of like work across threads. When thousands of texts change at once, each is checked and shaped on a worker, and the results are applied in order afterward, so the frame is the same however many threads made it. A worker is a shaper of its own on the engine's shared fonts, learning the pairs of characters it meets as the engine does. Text it can't lay out (text needing the platform's fonts, or running right to left) is left for the engine to lay out after.
- New crate `sprig-jobs`, in `sprig` as `sprig::jobs` (with `Jobs` and `Pool` at the top): the one-method `Jobs` trait (run a batch, return when it's done) and the `Pool` a document splits work with. Give a document your engine's job system with `doc.set_jobs(Pool::new(jobs))`, or keep updates on their thread with `Pool::serial()`. `jobs::Scoped(n)` runs a batch on scoped threads, for hosts with no pool and for tests. The default feature `threads` uses rayon's global pool; `default-features = false` leaves rayon out.
- Waking a pool's threads costs about what laying out a thousand numbers does on four-core machines, so a batch is split into runs of at least 2048. A table of 1,000 live numbers stays on the calling thread and is as fast as before.
- Bench: the start from nothing to the dashboard's first frame is now the "Startup" scene, held to a 33 ms budget (two frames at 60 Hz) rather than raced. The run prints whether each library is within it. Every other scene sets each library up before timing.

## 0.28.2 — Leaner glyphs, cheaper changing text

- A laid out glyph is 32 bytes, down from 40: its cluster offset is kept as 32 bits (`Glyph::cluster` is a `u32`). Every paragraph's glyphs take a fifth less memory.
- A glyph run whose text changed is written to the GPU whole the next time it changes, without hashing its glyphs to compare with what was there. A text that changes every frame, such as a counter or a clock, no longer pays for a comparison that always fails. A text that changed once and then only changes color has its instances rewritten rather than its colors alone.
- A patched glyph run's origin is rounded once, not twice. With the two changes above, a resize of the dashboard is about 5% faster and a frame of 1,000 live numbers about 1% faster.

## 0.28.1 — Leaner layout boxes and GPU buffers

- A cold start of the 1,500-card dashboard is 2.7% faster. Each layout box no longer carries a 56-byte copy of the input it was last laid out with. Only boxes of a fixed size keep one, in a side table, since they are the only ones laid out again on their own.
- GPU buffers that outgrow their room are made an eighth bigger than what the build fills, or twice their old size if that's more. Before, they were rounded up to the next power of two. A first build far past the starting size no longer makes, and clears, up to twice the memory it uses: the dashboard's instance buffer is 1.4 MB, down from 2 MB.

## 0.28.0 — The window as a pipeline of threads

- The window runs as a pipeline of three threads, as an engine runs: `sprig view` and `sprig::window` take the system's events on the window's thread, run the page (input, hit tests, styles, layout, the display list) on a second, and upload and present on a third. A long restyle or layout no longer holds up the window's events, and the GPU's work no longer holds up the next frame. `Options::threads` (on by default) or `sprig view --one-thread` turns it off.
- The page's thread sends a frame delta only when something changed, an animation plays, or the system asks for the window again. The render thread hands deltas back after presenting, so the display's vsync paces the page: with two in flight, a busy page never gets more than one frame ahead.
- New: `RenderCore::forget_glyphs` and `Renderer::forget_glyphs` empty the glyph atlas for a display list from another text engine, whose font numbers may name other fonts. The window calls it when it reloads a page.
- The window's input handling is one `Page` type driven by both modes, and is tested without a GPU or a window: input in, frame deltas out, checked against a document of the test's own.

## 0.27.0 — A render core for any GPU API

- New: `sprig::render`, the GPU renderer's core, with no GPU API attached. A `RenderCore` builds and patches a display list's draw data: instance records, atlas coverage, passes and one WGSL shader (`sprig::render::SHADER`). An engine with a renderer of its own (a console's, Unreal's, a custom Vulkan or D3D12 one) owns seven buffers, an R8 atlas and a texture per layer. After each call it grows what the core says to, copies the listed writes, and replays the passes. The crate docs give every binding.
- Writes are byte ranges of the core's own copy of each buffer, so nothing is copied twice. Glyph and path coverage waits in one pooled arena instead of a new allocation per mask.
- `sprig::gpu` (wgpu) is now a thin backend over the core, under 900 lines, and the model for writing your own. Its API is unchanged; `Renderer::core` exposes the draw data it draws.
- The wgpu backend stages all of a frame's writes in one piece of staging memory, patches included (they used one slice per write before).
- A new test replays every write the core lists into plain memory after each kind of change (hover, recolor, text, transforms, transitions, page growth, view moves) and checks that it matches the core's records. It needs no GPU, so a patch that forgets a write fails on any machine.

## 0.26.0 — One crate

- Sprig is one crate from outside: depend on `sprig-ui` and write `use sprig::Document`. It re-exports every stage as a module (`sprig::dom`, `sprig::style`, `sprig::text`, `sprig::layout`, `sprig::paint`).
- Features: `wgpu` adds the GPU renderer as `sprig::gpu`, and `window` adds the live-reloading window as `sprig::window`. With no features, no GPU or windowing code is compiled, for engines that draw with a renderer of their own from the display list or from frame deltas.
- Breaking: the crate that held `Document` is now `sprig-document`, an internal part of Sprig. Code that used `sprig_ui::` uses `sprig::` instead.
- The CLI, the web renderer, conformance and the bench now use `sprig-ui` alone, as any user would.
- Docs: Speedline isn't a dependency. Only its testing method (a CPU reference that the GPU output is compared against) shaped Sprig, and `<scene>` is still planned.

## 0.25.0 — Threads, and the playground plays animations

- Threads: a document and its renderer can run on threads of their own, as a pipeline, so the thread that runs the game loop does no layout at all. After each update, `Document::record_delta` copies what changed into a `FrameDelta`: the commands the update changed, their glyphs, the clock and transitions, and the fonts the text engine gained. The renderer's thread applies it to its `Mirror`, its own copy of the list and glyphs, then patches or prepares from that. Neither thread waits on the other. Both sides cost what changed, not the page's size. Two deltas passed back and forth reuse their buffers, so a steady stream of frames allocates nothing. A skipped delta panics instead of drawing a stale frame.
- Renderers take glyph outlines from any `GlyphSource`: the document's `TextEngine`, or a `Glyphs` of their own on another thread, which shares the fonts' data without copying it. `Renderer::prepare`, `Renderer::patch` and the CPU renderer used to need the document's `&mut TextEngine`, which kept rendering from overlapping the next update. Existing calls that pass the engine still compile.
- `DisplayList` has a `Default`: an empty white page.
- Playground: a page with an animation or transition running plays by itself, as a browser shows it. A one-shot animation stops at its end; Pause holds it until another sample is chosen. Render results say whether the page is `animating`.

## 0.24.0 — Text entry and on-screen keyboards

- Text entry: `<input>` is a one-line text field with `value`, `placeholder`, `maxlength` and `type="password"`. `:placeholder-shown` matches while the placeholder shows. Other `type`s are a warning and act as text.
- Up to eight users edit fields apart, even the same field at once. Each has their own caret and selection, in their own color. One user's typing shifts the others' carets instead of moving them. `Document::value`, `set_value`, `editing`, `selection`, `select`, `selected_text` and `insert_text` drive it from the host.
- In a field, the arrow keys, Home and End move the caret (with Shift, they select), and Backspace, Delete and `Key::SelectAll` edit. Up and Down still move the focus. A click puts the caret by the point. The text scrolls to keep the caret in view. Enter is `KeyOutcome::Submitted`, and edits are `KeyOutcome::Edited`.
- On-screen keyboard: `Document::set_keyboard_mode(user, KeyboardMode::OnScreen)` makes Enter or a click on a field open Sprig's keyboard for that user alone, below the field. It has Shift, a symbols page, Back, space and Done. The user's d-pad stays among its keys, and other users can't focus them. Local players type at once, without a console's own keyboard pausing everyone's input. `sprig view --on-screen-keyboard` turns it on.
- Carets, selections and keys are elements (`sprig-caret`, `sprig-selection`, `sprig-keyboard`, `sprig-key`), so pages restyle them with CSS. Moving a caret repaints only the caret.
- `sprig view` types into fields. It also activates buttons and links on click, and Escape leaves a field before it closes the window.
- Fix: an absolutely positioned inline element (a `span` with `position: absolute`) is laid out as a block, as in CSS. It used to get no box at all.
- Fix: `button` is `box-sizing: border-box`, as in browsers, so `width: 100%` buttons fit their cell.
- `examples/players.html` is a four-player character select, with a name field per player in their own color.

## 0.23.0 — Transitions on the GPU

- CSS transitions: `transition` and its longhands `transition-property`, `-duration`, `-delay`, `-timing-function` and `-behavior`, on `color`, `background-color`, `border-color` and `opacity`. Easings are the named ones, `cubic-bezier()` and `steps()` with every step position. Text that inherits a transitioning color follows it.
- Transitions run on the GPU from the clock. Starting one paints only what the change itself would have painted. After that, a frame where only time moved restyles, lays out and paints nothing, and the GPU renderer uploads four bytes (`Renderer::set_time`). The CPU renderer draws the same frames from `DisplayList::time`, and the two are image-compared along a transition.
- A transition turned back halfway returns from where it is, as quickly as it came (CSS's reversing shortening). One also stops when its property changes without a transition, or when `transition-property` stops covering it. `Document::transitions` lists those running, and `is_animating` stays true while any runs, so `sprig view` keeps drawing until they end.
- Naming a property Sprig doesn't transition yet in `transition-property` is a warning. That property changes at once. `linear()` easing with stops is a warning too, naming what to use instead, and the declaration is ignored.
- `examples/menu.html` fades its buttons' and panel's colors.

## 0.22.1 — Play in the playground

- The playground has a **Play** button: time runs with the clock from the **Time** box, so Lottie clips and CSS animations play. Each frame is drawn as soon as the one before it is shown, so a slow drawing skips frames rather than falling behind; typing a time while playing plays on from it, and a renderer that fails stops playback.

## 0.22.0 — Users, focus and keys

- Users: a document tells up to eight people apart (players at one screen, each with a cursor and a controller), and each has their own pointer, press and focus. `Document::set_hovered(user, element)` and `set_pressed(user, element)` move one user's, and an element stays `:hover` (or `:active`) until every user has left it. `:hover-by(n)`, `:active-by(n)`, `:focus-by(n)`, `:focus-visible-by(n)` and `:focus-within-by(n)` style one user's state, numbered from 1. `set_hovered` takes the user in place of the element it moves from.
- Focus and keyboard navigation, per user. Each user can focus one element, and two can focus the same one: buttons, links with an `href`, text fields and anything with a `tabindex` can take it, unless they're disabled or not rendered. `Document::focus`, `focused`, `is_focusable`, `focus_next` (Tab order, as HTML has it: positive `tabindex`es first, then document order, wrapping around), `focus_toward` (the nearest focusable element in a direction, for arrow keys and a gamepad's d-pad) and `focus_at` (what a click focuses). Moving the focus scrolls the scroll containers it's in as little as shows it, and `element_rect` says where it is for a host that scrolls the page.
- `Document::key_down` and `key_up` take a user's Tab, Enter, Space and arrow keys, acting on that user's focus alone. Enter activates the focused button or link, Space a button when it's let go (`:active` while it's down), and the host is told which with `KeyOutcome::Activated`.
- `:focus-visible` (focus from the keyboard, or from a script after it, not from the pointer) and `:focus-within`. The user-agent style sheet rings focused buttons and links with `:focus-visible`.
- `sprig view` moves the focus with Tab, Shift+Tab and the arrow keys (the arrows scroll the page while nothing is focused), focuses what you click, and prints what Enter or Space activates. `examples/menu.html` is a game menu to try it on.
- The `tabindex` attribute is known, so it isn't reported as a mistake.

## 0.21.2 — One staging piece per frame

- The renderer stages a frame's buffer writes in one piece of staging memory rather than one for each buffer, so a first frame (whose writes outgrow a staging chunk) makes one staging buffer, not several.

## 0.21.1 — Grid items laid out once

- Text in a box with padding or a border is measured at the width its content box has, not its whole width. Before, text a little too wide for its content box could be measured as one line while it was laid out on two, so its box (a card in a grid, say) came out a line short and the text spilled out of it.
- Grids start faster. A grid item that lays out the same whether or not its height is given (a block of text, labels and buttons) is laid out once as its row is sized, rather than measured for the row and laid out again in it.
- Pages start faster when they have no `<svg>` or `<lottie>` tags: the tree is no longer searched for them.

## 0.21.0 — Playground editor with Sprig-aware completion, and a steady drawing

- The playground's editor is Monaco, loaded from a CDN, with a plain text box kept for when it can't load. HTML and CSS are highlighted. Completions and hovers come from `sprig spec`, so they offer what Sprig supports: elements and attributes in the markup; properties in style sheets and `style` attributes, with planned ones marked; each property's keywords and functions; colors; the page's own custom properties; and pseudo-classes in selectors. Diagnostics show as squiggles too.
- The playground's drawing no longer flickers or shows scrollbars that come and go. It is exactly as wide as its pane, measured in fractional pixels (the rounded width could be up to half a pixel too wide), and the scrollbar's room is kept. It's only drawn again when the pane's size really changes. The status line can no longer wrap the header and resize the pane.
- The published playground draws pages that have diagnostics again. Before, any warning or error made it say "can't draw", because the diagnostics spanned several lines of what should have been one.
- Changing text is faster. Glyphs already in the atlas are written in a loop of their own and snapped to the pixel grid with one conversion. Layout marks the boxes it has already gone up through instead of searching the path it took before.
- Benchmark: cold starts upload with no staging memory or buffers for every library, as Sprig's renderer does with each new start, and the other libraries' font textures are uploaded too.

## 0.20.1 — Every library's GPU upload timed the same way

- The benchmark times every library's upload to the GPU the same way: the immediate mode libraries' vertices and indices are written into a wgpu staging belt and copied into GPU buffers inside their timed frames, as Sprig's own upload always was, and each library's commands are submitted after its frame. Before, only Sprig's frames included an upload.

## 0.20.0 — System fonts

- System fonts: `Document::set_system_fonts(true)` (or `--system-fonts` for `render`, `view`, `check` and `dump`, `Options::system_fonts` in sprig-host) finds font families among the fonts installed on the machine, as a browser does. Faces are matched by family name, weight and style, with italic faces and variable weight axes; `serif`, `monospace` and `system-ui` stand for the platform's own families; and characters the chosen font lacks (CJK, Hangul, Devanagari, symbols) are drawn from the platform's fallback fonts. Fonts the host adds come before installed fonts of the same name. It's off by default, so every machine draws a page the same way with the built-in Inter.
- The installed fonts are found by one scan of the platform's font directories per process, which reads only each file's name, OS/2 and fvar tables; a font's file is loaded when a page first names it.
- The local playground has a **System fonts** box, and with it ticked the browser pane draws the markup with the same installed fonts.
- The playground's asset route builds on Rust 1.93 again.

## 0.19.0 — Playground on the web

- The playground is on the web at https://azazel-labs.github.io/Sprig/: the samples to edit, drawn as you type by Sprig built as WebAssembly, in a worker in the page. The Pages workflow builds and publishes it on every push to main, with the conformance report at `conform/`.
- **Compare with browser** shows the same markup as the browser draws it, in a third pane that scrolls along with Sprig's. The font names Sprig draws with its built-in Inter (`sans-serif`, `system-ui`, `Segoe UI`, `Arial` and the like) stand for Inter there too, so the two differ by what each engine does, not by which fonts are installed. It works in `sprig playground` too.
- `sprig playground --export DIR` writes the playground as a static site that draws in the browser, given `sprig-web.wasm` beside it. `sprig-web` is the CPU renderer as a plain WASI command (arguments in, the page on stdin, JSON and RGBA out), so the web build needs no bindings and no unsafe code.
- A restyle in a document with no `svg` element no longer looks for SVG roots to lay out again.

## 0.18.1 — Animations drawn in place

- A list of animations (spinners, say) draws each frame over what it drew. With nothing restyled, an animation that draws as many commands as it did writes them straight into the display list, changing only what differs, instead of drawing every copy afresh and comparing it: a hundred spinners take an eighth less a frame.
- Paths snap to quarter pixels by converting to integers rather than calling floor and round, which are calls into a math library on targets without those instructions.
- The GPU renderer looks up the last few path masks it used before its atlas map, as copies of one animation draw the same few paths over and over.
- A scroll container's scroll range is kept between frames and taken in from what moved in place. A long list whose rows move as it scrolls reads the few rows that moved, not every box it holds, falling back to reading them all when the row that reached furthest no longer does.
- A text that changes is asked first for the sizes that need it unwrapped, so a layout that can't be reused is found before any wrapped line is shaped. A long list that scrolls shapes half as many lines a frame.
- The Profile workflow can match a function by its whole name (`=name` in `within`), so a bench's timed closure isn't matched by the generic named after it.

## 0.18.0 — Text that changes in place

- Plain text that changes in place (a table of live numbers, a clock, a counter) takes a lane of its own. When only text nodes changed, each one plain, in one style, on one line, and still within the size its layout allowed for it, layout shapes the new text straight into its paragraph and leaves every box around it alone, and painting writes the new glyphs straight into the text's command. Text that leaves its envelope, wraps, or is restyled goes the usual way.
- The GPU renderer writes nearby instance records that changed in one copy instead of a copy each, as when a resize changes two records in every row, and places a glyph run's glyphs that the atlas already holds in a tight loop of their own.
- Text that has changed before gets half as many glyphs again to grow into, and three at least, rather than as many again: a table of numbers uploads a quarter less each frame.
- A first frame makes room for its display list and its GPU instances once, from how many boxes, commands and glyphs it has, instead of growing into them.
- glyphux-gpu 0.6.5, which shapes plain ASCII lines in one pass.
- The Profile workflow can show where the time in a function comes from by the Sprig functions that called it (`^name` in `within`), for page faults, the allocator and copies, whose callers are mostly inlined.

## 0.17.8 — Group origins once

- A restyle works out each group's origin once rather than once per box in it, and checks a group's transform by its move alone.

## 0.17.7 — Inline transform checks

- Drawing inside a group costs what it did before groups: the checks for whether a transform only moves things, and the bounds through one, are inlined into the GPU build where every instance and glyph uses them, as is the rounding that snaps each glyph.
- A restyle no longer looks at each element again to tell whether it still draws nothing: whether it's an svg or a canvas is kept from the build, and the media that's playing is only looked up when some is.
- The Profile workflow can profile a base commit on the same runner beside head, with both runs' times, as runners differ more than versions do.

## 0.17.6 — Lighter restyle patches

- A restyle patches each box with less work: a group's transform that's as it was isn't rebuilt and compared, a box with no clip path or mask, before or now, skips building one, and only a box that drew nothing is checked for whether it still draws nothing anywhere.

## 0.17.5 — Cheaper drawing in groups

- Drawing inside a group costs less: on the GPU, culling and placing what's drawn through a transform that only moves from its parent's takes the parent's bounds with the move added, without composing the two, and a group's corner is rounded down inline rather than through a call into libc.

## 0.17.4 — Boxes that draw nothing stay put

- A box that draws nothing and opens nothing (a paragraph in a card: no background, border, shadow, outline, clip, mask or drawing of its own) isn't drawn again when a relayout moves or resizes it, as when a resize widens every card. One restyled to draw something is.

## 0.17.3 — Restyles join across groups

- A restyle that changes every card (a theme) hands out one range again, not one for each card: changed ranges with only the transforms around groups between them are joined, and the GPU renderer passes over a transform in a range that didn't change. `Damage::Paint` ranges can take in those few unchanged transform commands.

## 0.17.2 — Scrolling skips its rows

- Scrolling a list whose rows are groups is cheap again: a patch on the GPU composes again only the transforms that aren't offsets from the one around them (a scroll container's), not one for each row, and works out a row's when something asks for it.

## 0.17.1 — Rows keep their transforms when scrolled

- Scrolling a list whose rows are groups uploads one transform again: on the GPU, a transform that only moves, with none inside it (a row's, a card's), is kept as an offset from the one around it, so a scroll rewrites only the scroll container's record. A patch now uploads only the transform records that changed, not every one after the first.

## 0.17.0 — Retained groups

- Retained groups: a box with two or more children that doesn't clip, scroll, transform or mask draws its background, border and contents in its own coordinates, through a translation to the whole pixel at its corner. When it moves (a resize that reflows cards, a row pushed down by the one above), only that translation is rewritten: what's inside keeps its commands, and on the GPU, its instances.
- Commands inside a group are in the group's coordinates. `DisplayList::flattened` gives the list with those translations folded in, in page coordinates.
- On the GPU, a glyph run drawn through a transform that only moves is placed all at once when the clip holds it, as one with no transform is, and a full rebuild moves its instances from the last upload.
- The CPU renderer places a canvas inside a transform once, where it was placed twice.
- On the GPU, a canvas drawn straight into its pass moves with a transform a patch rewrites, with no rebuild.

## 0.16.11 — Flex text measured from its paragraph

- A flex row's text (a button's label, say) is measured from the paragraph it already keeps, so laying the page out again (a resize) doesn't look its text up again.

## 0.16.10 — One-pass text shaping

- Text that changes each frame is shaped straight into its glyph list in one pass, with no list in between (Glyphux 0.6.4).

## 0.16.9 — Patches skip the carry-over check

- A new paint list no longer looks for text to carry over from a list that isn't there.

## 0.16.8 — Text read as UTF-8 once

- A text that changes (a counter, a clock) is read as UTF-8 once per frame instead of six times: short strings now compare, hash, measure and copy by their bytes.

## 0.16.7 — Colors packed without casts

- Colors are packed for the GPU without a float-to-integer conversion per channel: the four channels are rounded together, in one register. A channel exactly halfway between two 255ths now rounds to the even one.

## 0.16.6 — Paint list emptied in place

- Rebuilding the display list empties the old one in place: only an animation's or svg's path commands are moved out, to keep their path memory, and the rest are dropped where they are rather than each copied out first.

## 0.16.5 — Smaller paint commands

- Display list commands are 120 bytes instead of 144, small enough to copy inline: a gradient brush is shared, and kept in its path's own coordinates, so moving or scaling a path's command (a lottie frame drawn somewhere new, a page drawn at another scale) no longer rebuilds its gradient.

## 0.16.4 — Cheaper glyph run keys

- The GPU backend tells a glyph run that only moved or changed color from one with other glyphs with half as much hashing: a glyph and its place along the line make one word, and the baselines go to a second hash beside it.

## 0.16.3 — Glyph room in one step

- The GPU backend makes room for a run of glyphs that may grow in one step, not an instance at a time.

## 0.16.2 — Texts read out in place

- Reading the layout of moved boxes out again writes each of their texts' layouts over the last one in place. A text with the same content and lines as before keeps what it shares, without dropping and counting it again.

## 0.16.1 — Smaller paint index

- Rebuilding the display list (on a resize, or anything else that moves boxes) writes a third as much per box: where each box's commands are is kept as 32-bit positions, without an `Option` around each. Boxes without an outline skip its corner math.

## 0.16.0 — Fonts learned once per process

- glyphux 0.6.3: what one document's text engine learns of how plain ASCII shapes in each font (the font's analysis, and the kerning between letter pairs) is shared with every document made after it in the process. A second window, a game's next menu or a reloaded page lays out its labels without analyzing the font or shaping letter pairs through the full shaper again. Only the first document to use a font pays for it.
- A minor version: the 0.15 series added floats and `clear`, `contain`, and a long run of speedups to live text, cold starts and restyles.

## 0.15.80 — Shared layout styles

- Building the layout tree, elements that share a computed style share one layout style: the boxes of a page of repeated cards are styled without converting and comparing a style for each. Anonymous text boxes share the default style the same way. Styles with lengths kept for their element (math functions with percentages) or in viewport units are still converted for each.

## 0.15.79 — Paragraph ids per thread

- Each laid-out paragraph gets its id without an atomic operation: a thread takes a block of ids at a time.

## 0.15.78 — Lines added in place

- Text lines are added to a paragraph in place, so a one-line label no longer moves its line in and out of a temporary.

## 0.15.77 — Last face

- The GPU renderer remembers the face its last glyph run drew in, so runs side by side in one font and size (a table of numbers) skip looking their face up again.

## 0.15.76 — Glyphux 0.6.2

- Text uses glyphux 0.6.2, whose one-line path for the usual label or number checks the text, finds its script and shapes it in two passes instead of six: a number that changes every frame is laid out sooner.

## 0.15.75 — Floats

- `float: left | right | none` and `clear: left | right | both | none`, in sprig-flow. Clearance follows CSS 2.2 section 9.5.2, forced clearance included. A block that's its own formatting context (`flow-root`, `overflow` other than `visible`, `contain`) fits beside floats, and a formatting context's root grows to hold its floats. A floated element is blockified, so a floated `span` takes its width and height. A float paints after the in-flow boxes beside it, in the box holding it.
- `contain: none | content | [layout || paint || style]`: layout and paint containment make a box its own formatting context, and paint containment clips as overflow does. `size`, `inline-size` and `strict` report an unsupported value.
- Not yet: text doesn't wrap around floats (a paragraph beside one sets its lines across its whole width), `inline-start` and `inline-end` report an unsupported value, and a float inside an inline element is laid out with the inline's text, with a warning.
- Pages with no floats keep every cached and incremental layout path. While any box floats or clears, a block in another box's formatting context is laid out afresh each time it's asked, since its cache doesn't know which floats came before it.
- Conformance: 3807 of 6800 cases pass, up from 3641 (floats 166 of 200, up from 32).

## 0.15.74 — Fewer calls per box

- Painting a box no longer goes through an array's `map` for its corner radii, border widths and border colors, a loop the compiler left as a call of its own for each: they're built side by side in place. A box with square corners (most boxes) skips working out its radii.
- Glyph runs round their origin with `round_px`, the same result as `f32::round` for every input but in a few instructions, instead of a math library call (a CPU without SSE4.1 has no rounding instruction).

## 0.15.73 — Inlined accessors

- The small accessors other crates call on every element and glyph (the tree's node, parent, child and sibling lookups and its child iterator, a style's lookup, length and color resolution, a layout's box lookups, glyph snapping) can be inlined across crates, so an application built without link-time optimization doesn't pay a call for each.

## 0.15.72 — Single-line glyph runs

- A run of text on one line with nothing cut is painted straight from its glyphs, without checking each glyph for a line break or a cut.

## 0.15.71 — Fewer cold-start allocations

- Every text engine shares the built-in fonts' bytes instead of copying both into each new document, and a paragraph laid out on the ASCII path makes room for its glyphs at once instead of growing their list glyph by glyph. A cold start makes about 2,800 fewer allocations.
- The bench's cold start lets go of each used renderer after timing, as it already made each one beforehand: destroying pipelines is the GPU backend's cost.

## 0.15.70 — Quicker glyph placement

- Glyphs snap to the nearest quarter pixel in one step, counting quarters, and a run finds the slots its glyphs already have without leaving the loop that places them.

## 0.15.69 — display: flow-root

- `display: flow-root`: a block that starts a formatting context of its own, so its children's margins don't collapse through it. 8 more conformance cases pass (3641, 53.5%); most of the rest also float.

## 0.15.68 — Stretch sizes

- `width: stretch` and `height: stretch` fill the space a box is in, less its margins. 48 more conformance cases pass (3633, 53.4%).

## 0.15.67 — Paged glyph slots

- A face's glyph slots are kept in pages of 128 glyph ids, made as runs first draw in them, so fonts whose digits and letters sit at high glyph ids (Inter) find them in the table too. Glyphs snap with a truncating conversion instead of libm's `floor` and `round`.

## 0.15.66 — Implicit grid tracks

- `grid-auto-rows` and `grid-auto-columns` size a grid's implicit tracks (one or more sizes, used in turn). 38 more conformance cases pass (3585, 52.7%).

## 0.15.65 — Implicit head end

- As in HTML, `<body>` closes a `<head>` left open (its end tag is optional), and a second `<head>` inside the first is left out with a `duplicate-head` warning, instead of the whole body ending up in the head. 26 more conformance cases pass (3547, 52.2%).

## 0.15.64 — Dense glyph slots

- The GPU renderer finds a glyph's atlas slot by its id and subpixel offset in a table for its run's font, size, skew and blur, instead of hashing the whole key for every glyph, and rounds a run's origin once instead of per glyph.

## 0.15.63 — sprig playground

- `sprig playground` serves a local page with an editor beside Sprig's drawing of it, redrawn as you type (on the GPU when there is one), with the diagnostics under the editor (click one to select its text), a menu of samples to start from, a time box for animations and a switch to the CPU reference renderer. Edits are kept per sample until Reset.
- Five new examples: flex cards, a grid dashboard, text styles, decoration (gradients, shadows and radii) and transforms.
- `Document::load_links_with` and `load_animations_with` load a page's files from a reader instead of a folder.

## 0.15.62 — CSS roadmap: M6

- `float`, `clear`, `vertical-align`, `filter`, `backdrop-filter`, `perspective` (with `perspective-origin`, `transform-style` and `backface-visibility`) and `content` are planned for a new milestone, M6, and `animation` joins transitions in M3. `sprig check` and `sprig spec` report them as planned instead of unsupported. M6 also plans vello-rendered svg and lottie layers for drawings too large or too animated for the path atlas.

## 0.15.61 — One-pass ASCII lines

- The usual label or number, one run of printable ASCII with no width to wrap in, is shaped and placed in one pass straight into the paragraph (Glyphux 0.6.1's `ascii_line`), skipping the line breaker and the copy from Glyphux's glyphs into Sprig's.

## 0.15.60 — No svg walk without an svg

- `Document::set_text` no longer climbs every ancestor of the text looking for an `svg` on a page without one (about 4% of a Live numbers frame): the document notes whether it has an svg whenever nodes are added.

## 0.15.59 — Every character reference

- Markup decodes every named character reference HTML has (all 2,125, such as `&ZeroWidthSpace;` and `&NotEqualTilde;`, two code points), not a short list; the table is written from the WHATWG's list by `scripts/gen-entities.py`.
- Numeric references read as browsers read them: zero, a surrogate or a number past the last code point is U+FFFD, and 0x80 to 0x9F is the Windows-1252 character there.
- 132 more conformance cases pass: 3,521 of 6,800 (51.8%).

## 0.15.58 — Conformance report fix

- The conformance report reads its results again: a measurement that rounded to a whole number (5.9996 to `6.`) was written as JSON no reader accepts.

## 0.15.57 — Doc fixes

- The API docs build without warnings again, as CI checks: broken doc links in sprig-hash and sprig-flow and a malformed table in sprig-flow are fixed.

## 0.15.56 — Conformance suite

- A conformance suite, in `conform/`, checks Sprig's layout against Chrome's. It holds Taffy's 1,717 test pages, which cover block, flexbox, grid, floats and more, each laid out by Chrome in four variants: border-box or content-box, left-to-right or right-to-left. Sprig lays out each page in its 6,800 cases and compares every element's border box with Chrome's, to the pixel. `cargo run -p sprig-conform --release` prints pass rates by group and variant and the warnings on the most failing cases. It also writes `target/conform/index.html`, a page for browsing the results that draws Chrome's boxes over Sprig's for each case. Today 49.8% of cases match: 74.5% left-to-right and 25% right-to-left, since Sprig doesn't read `direction` yet. `conform/passing.txt` lists the cases that pass, and `cargo test` fails when one stops passing. CI runs the suite on every push, puts the tables in the run's summary and keeps the page as an artifact. `sprig spec` lists the properties Sprig leaves out on purpose under `left_out`, each with what to use instead.

## 0.15.55 — First-build reserves

- A first build sizes its buffers up front instead of growing them as it fills them. This covers the text leaves, the shaping cache, the blocks' elastic records, the layout's lists of texts and items, the display list's glyph buffer and its index of text runs. Building the benchmark dashboard now allocates 17.9 MB instead of 20.5 MB, in 12.4k allocations, and none of these buffers is reallocated along the way. Later builds already reuse the buffers they grew.

## 0.15.54 — smaller layout caches

- A box's layout cache keeps three of its nine measurements in itself and the rest in a box made the first time a node is measured more ways than that, which none of the benchmark's are: the cache shrinks from 392 bytes to 184, and building the benchmark dashboard allocates 2 MB less (22.4 MB to 20.5 MB). Which measurements are kept, and which make way, is as before.

## 0.15.53 — one glyph buffer

- A display list's glyphs are in one buffer, `DisplayList::glyphs`, and a `Cmd::Glyphs` run holds where its are (a `GlyphRun`, read with `DisplayList::run`), rather than a vector of its own: building the benchmark dashboard makes 4,500 fewer allocations (17k to 12.5k), and a renderer reads every glyph from one place. A patch rewrites a run in place when it keeps its glyph count and adds it at the end otherwise; the list is built again once more glyphs are in no run than in runs (and more than 16k). `DisplayList::patch_scaled` copies a patch's commands into a scaled list, in place of scaling each command, and `Cmd::scaled` is no longer public. Two lists are equal when they draw the same glyphs, wherever those are in their buffers.

## 0.15.52 — pooled layout scratch

- Flex and block layout take their item and line vectors from per-thread pools and give them back, so laying a tree out again allocates nothing once the pools hold a vector for each level of nesting: steady frames of Resize and Spinners allocate nothing at all, and Long list's layout nothing.

## 0.15.51 — letter spacing

- `letter-spacing` (`normal` or a length, negative too) spaces page and svg text, where it was planned: it goes after each character, so a ligature or a letter with its marks takes it once, and wrapping, alignment and decorations see the wider text. An `em` is of the font size where it's declared, and descendants inherit those pixels, as in CSS. Changing it lays the text out again. Glyphux 0.6.0 spaces the glyphs as it shapes them. `TextRun` has a new `letter_spacing` field.

## 0.15.50 — Sprig's own box layout

- Sprig lays out with its own crate, `sprig-flow`: a copy of taffy 0.16 (MIT, its notice kept in the crate) cut to the block, flexbox, grid and `calc()` paths Sprig uses. Its lengths are plain 64-bit values rather than tagged pointers, so it has no `unsafe` code, and taffy is no longer a dependency. Layout is unchanged; owning it is what lets its scratch come from pools next.

## 0.15.49 — Conic gradients

- `conic-gradient()` and `repeating-conic-gradient()`, with `from <angle>`, `at <position>` and stops at angles or percentages, in backgrounds (tiled like any layer) and `mask-image`, where they were warnings. The shader takes an angle per pixel, so a cooldown sweep or a pie of any size is one item. New `GradientKind::Conic` and `Paint::Conic`.

## 0.15.48 — Dotted borders

- `border-style: dotted` and `outline-style: dotted`, where they were warnings: round, antialiased dots a border width across, one at each end of a side and a whole number of steps of about two widths between. `Cmd::Border`'s `dashed: [bool; 4]` is now `dash: [Dash; 4]` (`Solid`, `Dashed`, `Dotted`).

## 0.15.47 — Background tiles

- `background-size` (lengths, `auto`, `cover`, `contain`), `background-position` (one or two values) and `background-repeat` (`repeat`, `no-repeat`, `round`, `repeat-x`, `repeat-y`), per layer and in the `background` shorthand, where they were warnings. Each layer's gradient is drawn in its tile by the shader, so a grid, stripes or dots of any size are one item. `Paint::Linear` and `Paint::Radial` have a `tile: Option<Tile>`. `space` and positions from an edge are warnings that say what to use instead.

## 0.15.46 — Decoration styles

- `text-decoration-style` and the `text-decoration` shorthand take `double`, `dotted`, `dashed` and `wavy`, where they were warnings. Double lines sit a thickness either side of the solid one, dots and dashes are a repeating gradient started on a whole pixel, and a wavy line is a stroked path. `Decorations` lines are now `Decoration { color, style }`.

## 0.15.45 — set_class in place

- `Document::set_class` spells the `class` attribute again in place, rather than through a list and a joined
  string: switching a theme class on and off allocates nothing.

## 0.15.44 — Wrapped layouts reused sooner

- Text dropped from the cache gives its wrapped layouts straight back for the next text that wraps, rather than
  when its entry is filled again: a scrolling list makes a fifth fewer allocations a frame.

## 0.15.43 — Pooled damage ranges

- `Document::give_back` (and `PaintIndex::give_back`) take back the ranges a `Damage::Paint` handed out, once
  drawn, for the next update to fill: a host that gives them back makes no allocation for them frame to frame.
  The window host and the bench do. A spinning, steady page now allocates nothing per frame.

## 0.15.42 — Background layers

- Background layers: `background` and `background-image` take any number of gradients, split by commas, the
  first on top, with `background`'s last layer also taking the color. `ComputedStyle::background_image` is now
  a list. `background-color: none`, which was quietly dropped, is now an invalid value warning, as in CSS.

## 0.15.41 — Repeating gradients

- `repeating-linear-gradient()` and `repeating-radial-gradient()`, for backgrounds and masks: the stops, from
  the first to the last, repeat across the whole box. One whose stops span less than half a pixel draws as
  their average color. `Paint::Linear` and `Paint::Radial` gain `repeat`, and `Gradient` gains `repeating`.

## 0.15.40 — Fewer allocations

- Cold start allocates less than half as often (about 49k allocations to 23k on the benchmark dashboard).
  Short strings (text nodes, attribute values, laid-out text and the shaping cache's keys) are kept in place
  in a new `SmallString` up to 22 bytes, and an element's classes and attributes keep one in place with
  `Few`, now in `sprig-hash` and re-exported from `sprig-dom` and `sprig-text`. A text cut for an ellipsis
  reserves its glyphs at once instead of growing. `NodeKind::Text`, `Attr::value`, `InlineText::text`,
  `Element::classes` and `Element::attrs` change type; they read as before through `Deref`.

## 0.15.39 — Border styles

- Border and outline styles `double`, `groove`, `ridge`, `inset` and `outset`, per side. Double draws two
  lines a third of the width each; the 3D styles shade their sides a third darker or lighter, and black still
  shows a bevel. `border-style: dotted` now gives the reason it's refused, as the longhands did.

## 0.15.38 — Text overflow

- `text-overflow: ellipsis`: a line that runs past the end of a container with `overflow: hidden` or
  `scroll` keeps the glyphs that fit and ends in `…`, its shadows and decoration lines cut the same way. Text
  that fits draws as before, and a container that grows, stops clipping or drops the property draws its text
  whole again. A string value is a warning saying why.

## 0.15.37 — Text shadow

- `text-shadow`: any number of shadows, offset and blurred, under the text and drawn even where the text is
  transparent. A blurred glyph is rasterized once and cached like a sharp one, on the GPU and the CPU renderer
  alike. Lengths compute where they're declared, so `em` shadows keep their size in smaller or larger text.
  Svg text reports them, since it doesn't draw them.

## 0.15.36 — Outline

- `outline`, `outline-width`, `outline-style` (`solid`, `dashed`, `auto`), `outline-color` and `outline-offset`:
  a ring outside the border box, its corners following the box's, drawn after the element's children and
  outside its clip. Inline elements ring each line fragment over their text. Changing one repaints in place.

## 0.15.35 — Font shorthand

- The `font` shorthand: style and weight in either order (or `normal`), then the size, an optional
  `/line-height` and the family list, resetting what it leaves out as CSS does. `small-caps`, font stretches
  and system fonts (`caption`, `menu`...) are warnings saying why.

## 0.15.34 — Text transform

- `text-transform: uppercase | lowercase | capitalize` draws text in another case, in page and svg text. A word
  goes on across inline elements, so `<b>wor</b>ld` capitalized is "World". Changing it lays the text out
  again, and new text set in a transformed element is read again rather than copied as written.
  `full-width`, `full-size-kana` and `math-auto` are warnings.

## 0.15.33 — Text decoration

- `text-decoration` draws underlines, overlines and line-throughs: the shorthand (lines, `solid`, a color) and
  the `text-decoration-line`, `-color` and `-style` longhands. As in CSS, an element's lines reach the text of
  its in-flow descendants in the color it declared them in, and not an absolutely positioned box's.
  Underlines and overlines go under the glyphs and line-throughs over them, each snapped to whole pixels; the
  underline's position and thickness come from the font. A text's lines changing color repaint in place;
  lines that come or go draw the text again. Other line styles and `blink` are warnings, as is a decoration
  declared on an svg element, whose text doesn't draw them.

## 0.15.32 — One line held in place

- A paragraph's lines are held like its runs: a single line in place, more in a list (`Paragraph::lines` is now
  `sprig_text::Few<Line>`, which reads as a slice and iterates like one). Most texts are one line, so a frame of
  changing numbers allocates about a third less and a large page about 3,000 fewer times.

## 0.15.31 — One run held in place

- A text's runs and run styles, and the text cache's copy of its runs, hold a single item in place instead of in
  a list of their own (`sprig_text::Few`, also exported by `sprig_layout`; `InlineText::runs` and `run_styles`
  are now `Few`, which reads as a slice). Most texts are one run in one style, so building a large page
  allocates about a fifth less.

## 0.15.30 — Paths compared by identity

- Comparing a repaint with the last one no longer reads a shared path point by point: one path held by both
  lists is equal at once. A Lottie frame that draws a path just as the frame before did keeps that frame's
  path, so a screen of spinners compares each unchanged shape once per copy by identity alone.

## 0.15.29 — Room made up front

- A first build makes room up front for what it's about to hold: the page's nodes (about one per `<` in its
  source), its text leaves, and its display list's commands. Building a large page no longer copies these lists
  over and over as they grow, and an element's first attribute takes room for one, not four.

## 0.15.28 — Names looked up once

- Parsing a page looks up each distinct tag and attribute name among the ones Sprig knows once, not at every
  use: a page of many elements no longer scans the element and attribute lists for each tag. Unknown and
  planned names are still reported every time they appear.

## 0.15.27 — Intrinsic widths without wrapping

- A text's min-content width, when that's all layout asks for (a grid sizing fr columns, a flex row its
  minimums), is its widest word: the text is no longer wrapped at that width just to measure a height nobody
  reads.
- A block's sizes under a min-content and a max-content height, which block layout never tells apart, are
  worked out once.

## 0.15.26 — Plain text changes skip the inline walk

- Text whose characters alone change (a number counting, a label rewritten) takes its new characters straight
  into its leaf, without reading the leaf's inline content again, when nothing was restyled, the leaf is that one
  text node, and the text is printable ASCII that no `white-space` rule changes.

## 0.15.25 — Grids of equal columns laid out directly

- Grids of equal columns (`repeat(4, 1fr)`, `repeat(6, 40px)` and the like) filled row by row are laid out
  without taffy's general grid algorithm: one column share, one height per row, each item placed in its cell. The
  boxes come out exactly as taffy places them; grids of any other shape still go to taffy.

## 0.15.24 — Text moved, not drawn again

- Repainting a page in full (a resize, say) moves the glyph runs of text that only moved from the last display
  list, rather than reading every glyph of every paragraph again. Paragraphs now carry an `id` that changes
  each time they're laid out, which is how paint tells.

## 0.15.23 — Text moved by whole pixels

- A paragraph's text starts on a whole device pixel: its glyphs keep their quarter-pixel spacing from there,
  so text that moves by a fraction of a pixel no longer shimmers. A full build (a resize) moves the instances of
  each glyph run that only moved, all placed in one go, without looking up its glyphs in the atlas again. SVG and
  Lottie text is still placed to a quarter pixel, so it animates smoothly.

## 0.15.22 — Changed text patched a run at a time

- Text that changes is patched a run at a time: a glyph run with other glyphs than before goes straight into its
  slots, with one bounds check for the run, when its room holds every glyph and its clip holds them all. Text
  under a transform, or cut off by a clip, is still placed glyph by glyph.

## 0.15.21 — Glyph runs placed at once

- A glyph run built afresh is placed in its pass all at once when its clip holds every glyph, instead of one
  glyph at a time: one bounds check, one drawn-area update and one draw range per run.

## 0.15.20 — Direct glyph records

- Glyphs go straight to their compact GPU record instead of being built as a full instance and split, so building
  and patching text no longer copies and compares the 64 bytes a glyph doesn't have.

## 0.15.19 — Compact instances

- GPU instances are split into a 32-byte record every instance has, its color, and a 64-byte record with the rest
  that only shapes, borders, shadows, gradients and composites need. A text glyph is now 36 bytes instead of 96,
  so text that changes every frame uploads about a third as much, and full builds write less. A patch reuses an
  instance's own record for the rest and uploads it only when it changed.
- Layout reserves its box arrays for the whole tree before building, and the readout reserves its output, so a
  cold start no longer grows them step by step.

## 0.15.18 — Elastic blocks

- Blocks whose contents only stretch with them now resize without layout. When every box in a block stretches
  across it (auto width, fixed margins and padding, text that no longer wraps at that width) or is a leaf as wide
  as its content with room to spare, like a button, the block keeps a record of its last layout. At any other
  width the record holds for, the boxes in it keep their place and only their widths change. A window resize of a
  page of cards lays out the grid and skips the cards.

## 0.15.17 — Shared box styles

- Layout boxes with the same style share one copy of it. A style is 552 bytes, and a page of 1500 cards has about
  ten thousand boxes but only a few styles, so taffy now reads them from cache instead of walking megabytes of
  copies. Styles are refcounted: one no box has any more is let go of and its place reused.

## 0.15.16 — Glyph runs patched without comparing

- A glyph run patched with other glyphs writes its instances without comparing each with the one it replaces,
  and empties the room it no longer fills in one go.
- The glyph atlas keeps the glyphs it last looked up in a small table ahead of its map: a run of text asks
  for the same few again and again.

## 0.15.15 — Numbers within their envelope

- A number that changes again within its envelope (still one line, as tall, and within its grid column) takes
  it without the questions its box was asked being asked again one by one: what was laid out from its
  answers holds. Any new question it's asked drops the envelope.
- Patched glyph runs upload their room to grow into again: written side by side, runs make one copy, which
  costs less than a copy each of only what they fill.

## 0.15.14 — Patched glyph runs upload what they fill

- A glyph run patched in place uploads its instances only as far as they're filled, or were: the room it keeps
  to grow into, empty on the GPU already, isn't written again. Live numbers uploads about half as much a frame.

## 0.15.13 — Clipped content stays off automatic pages

- What a box that clips its overflow holds (a scroll container's content) no longer reaches the bottom of a page
  of automatic height, as a browser's page doesn't scroll to it: a virtual list of a million rows no longer
  makes the page millions of pixels tall. The root element's and the body's overflow is the viewport's, and
  clips nothing.

## 0.15.12 — Animations found once

- What each `lottie` element plays is found when its `src` or `loop` changes, or an animation loads, not every
  frame: the clock and paint look it up instead of reading attributes. Copies of an animation find whether their
  frame moved once.
- Paths with different keys compare unequal without reading their segments.

## 0.15.11 — Texts on pages of automatic height read out in place

- A text that moves boxes on a page of automatic height reads out again only what it moved, as it already did on
  a page of a set height, unless what moved may have been the page's bottom. The page grows to a new bottom lower
  than the rest. A virtual list's rows that scroll into view no longer lay out the whole page.

## 0.15.10 — Styles counted plainly

- Computed styles live in one store, held by id with plain counts, instead of each in an `Arc`: a restyle of
  thousands of elements took and let go of two atomic references an element, a tenth of a theme change. An element
  reads its parent's style where it is, without holding it.

## 0.15.9 — Glyph patches compare words

- A patch compares each glyph's new instance with its old one word by word, inline, rather than copying both and
  calling out to compare their bytes; changed text was spending a tenth of its frame there.
- Whether a changed text is in a drawing no longer looks `svg` up by name each time.

## 0.15.8 — Wrapped labels shaped the short way

- Glyphux 0.5.9: one-span ASCII text that wraps is broken into lines and shaped from what was already measured,
  without the general paragraph path's script, bidi and item analysis. Min-content sizing of flex text, which
  wraps at every word, gets cheaper with it.

## 0.15.7 — Texts that move boxes read out only what moved

- When a text change moves boxes but the layout keeps its shape (a fixed-height page, the same elements, the same
  viewport), the update reads out only the boxes taffy changed and the texts inside them, in place, instead of the
  whole layout and a diff of old against new. A virtual list whose rows rebind each frame no longer pays for the
  rows that stayed put.

## 0.15.6 — Scroll ranges found once a layout

- The scroll ranges an update finds as it keeps scroll offsets in bounds are kept for scrolling until the next
  layout, so a list scrolled every frame doesn't walk its content twice a frame to find how far it scrolls.

## 0.15.5 — Borders recolor in their color

- A border whose sides are all one color keeps it in the instance's color, so a theme that changes border colors
  uploads four bytes for it, as for a background, rather than the whole instance; colors a few instances apart
  are written in one copy.

## 0.15.4 — Recolors upload colors alone

- The GPU renderer reads each instance's color from a buffer of colors alone. A patch that only recolors (a
  theme switch, a hover) uploads four bytes for each instance it recolors instead of the whole instance, and an
  instance that comes out the same as before isn't uploaded at all.

## 0.15.3 — Animations repaint only their frames

- A box whose animation moved to its next frame, or whose svg drawing changed, repaints only what it draws in its
  content box; its transform, clips, mask, background and border are kept as they were.
- Animations are found by their `src` with a faster hash, and a looping animation's frame is found without a
  call into a software `fmod`.

## 0.15.2 — Labels laid out in one step

- glyphux 0.5.8: a one-span ASCII label whose kerning pairs are known is laid out straight from the font's
  advances, without the paragraph's runs, items and line breaking, so text that changes every frame (a table of
  live numbers) costs less to lay out again.

## 0.15.1 — Styles side by side

- Layout keeps the boxes' styles, caches and layouts in arrays of their own instead of in one record per box, so
  going through a box's children reads them close together: laying out a page of many boxes again (a resize)
  spends less time waiting on memory.

## 0.15.0 — Translates that don't restyle

- `Document::set_translate` moves a box by an offset the host gives, before its own `transform`, as CSS's
  `translate` property does. Nothing is restyled or laid out: the next update rewrites the box's transform, and
  hit testing follows it. `Document::translate` reads it back.
- A virtual list places its rows this way, so a row that moves to the other end of the list no longer has its
  `style` attribute rewritten and restyled; only showing or hiding a row changes its style.

## 0.14.1 — Rows that lay out alone

- An absolutely positioned box whose width and height are set, or fixed by its insets, is laid out on its own
  when something inside it changes: the boxes holding it keep their layout. A virtual list's rows get the
  template's height set on them, so binding a row lays out that row, not the page, and scrolling the Long list
  scene allocates about 14 times a frame instead of 47.
- A virtual list's rows now sit in the block that gives the list its height, which is their containing block, so
  they're as wide as the list's content box wherever the list is on the page.
- Text layout keeps the paragraphs it lets go of to lay out into again, and layout keeps its text buffers between
  updates.

## 0.14.0 — Virtual lists, and inline styles that don't allocate

- `VirtualList` shows a list of any length in a scroll container with a screenful of rows: copies of the
  container's one element child, placed by transforms and reused as the list scrolls, bound to their items by a
  callback. A scroll that crosses one row rewrites one row. It finds the item under a hit, scrolls to an item,
  rebinds items whose data changed, and grows rows when the view grows taller.
- A new bench scene, Long list: a million rows, scrolled as the Scrolling scene's 10,000 are, against Dear ImGui's
  list clipper and egui's `show_rows`.
- A `style` attribute is parsed with lists the cascade keeps, keywords and units are lowercased without
  allocating, and a `transform` list is gathered on the stack and kept in one allocation: restyling an element
  through its `style` attribute went from about 22 allocations to 1.
- `Tree::clone_subtree` copies a node and what it holds.

## 0.13.2 — Restyles that don't read the element

- An element's matched rules are kept with whether it has declarations of its own (a `style` attribute, or an svg
  element's presentation attributes). An element restyled only for its parent's sake that has none is styled
  without reading the element at all.
- The Profile workflow's callers list every function that matches, each with its callers.

## 0.13.1 — Recolors that don't read the layout

- The paint index keeps what each text drew from: its glyph runs' styles, whether each was drawn, and its inline
  spans. A text that's only restyled is recolored from those and the new styles, without reading its paragraph
  or walking its glyphs. A patch that lays a text out again in place keeps them current.
- The Profile workflow takes function names to show the callers of, and lists the hottest lines with their
  functions.

## 0.13.0 — Scroll containers, and a faster frame everywhere

- Scroll containers: a box with `overflow: scroll` or `auto` scrolls by rewriting one GPU transform, however much
  it holds, and hit testing follows it. `Document::scroll_by`, `scroll_to`, `scroll_offset`, `scroll_range` and
  `scroller_at` drive it; `sprig view` scrolls the innermost one under the pointer with the wheel. Content that
  shrinks scrolls back with it at the next layout. The bench scrolls a 10,000-row list in about a microsecond a
  frame.
- Text leaves keep their unwrapped paragraph, ask the engine once per change, and lay out without taffy's general
  leaf algorithm; a text box with no padding, border, sizes or overflow of its own is laid out the same way. Text
  that changes lays out into its last paragraphs instead of the shared cache. Min-content width is read off the
  unwrapped glyphs instead of shaping each word again.
- Glyphux 0.5.4 to 0.5.7: text that fits on a line skips line breaking, ASCII kerning pairs are learned a text at a
  time, and ASCII text whose rules only change beside marks or split ligatures skips the shaper.
- Restyles: an element restyled only for its parent's sake reuses the rules it matched last time. Shared styles are
  kept in sets of four by hash, and an element remembers how its old style differs from the shared one it takes.
- Paint: text that's only recolored keeps its glyph runs and changes their color in place. A patch with many
  changes merges them with a bit per command instead of sorting them. A patched draw command writes its instances
  in place, a full GPU build fills the last build's vectors, and patched text gets more room to grow.
- Lottie: copies of an animation at the same frame and size draw it once, trims reuse shapes they flattened before,
  path keys hash a word at a time, and moving the clock looks only at the lottie elements.
- Against Dear ImGui on the same runner, live numbers take about 40% less time than at 0.12.6, a restyle about 40%
  less, spinners about two thirds less and a first frame about a quarter less.

## 0.12.8 — Every length unit, and calc()

- Lengths take every CSS unit: `vmin`, `vmax`, `lh`, `rlh`, `ex`, `ch`, `cap`, `ic` and their root forms, the
  small, large, dynamic and container forms of the viewport units, and `cm`, `mm`, `Q`, `in` and `pc`.
- `calc()`, `min()`, `max()` and `clamp()` work wherever a length or number does, with percentages, nested, and
  with `var()` inside. One with a percentage resolves at layout against what the percentage is of; a linear one
  costs layout a multiply-add.
- A resize lays out again elements sized in viewport units, which kept their old size when nothing else changed.

## 0.12.7 — Leaves keep their answers once they change

- A text leaf keeps what layout asked it only once its text has changed, so a first frame and a resize don't
  record answers for texts that never change.
- The Profile workflow's totals list functions with what they call, sorted by name.

## 0.12.6 — Fewer allocations at a first frame

- Glyphux 0.5.3: each font keeps the glyph of every ASCII character, so choosing a font for a paragraph no longer
  searches the character map for every character.
- The page's tag and attribute names are borrowed from its source instead of copied, unless they're written in
  capitals. What text leaves answered layout is kept in one list shared by every leaf, not a list each. A first
  frame of the bench's dashboard makes about a quarter fewer allocations.
- A restyle finds the svg each changed element is drawn in by walking down the tree once, not up from each
  element, and paint finds each element's texts from where the last left off.
- The Profile workflow shows who called into libc (copies, mostly).

## 0.12.5 — Text that moves nothing keeps the layout

- When a text changes, its leaf answers again everything layout asked it since it was last measured. If the
  answers are the same (or, in a grid of equal `fr` columns, its width still fits its column), no box moves: the
  boxes holding it keep their layout, and only the text is laid out again, in place, in the last frame's layout.
  A grid of live numbers updates with no layout pass at all.
- The text cache looks a paragraph up with one hash, drops a text's old content as soon as it changes, and keeps
  buffers that a frame still holds for later instead of dropping them. Font choices are remembered per family list.
- Taffy's `content_size` feature, which Sprig never read, is off.
- Live numbers in the bench take about a third less time.

## 0.12.4 — Numbers shaped without the shaper

- Glyphux 0.5.2: printable ASCII that a font only kerns (in Inter, letters but i and j, digits and most
  punctuation) is laid out from the character map, the advances and kerning pairs measured once, instead of going
  through HarfRust each time it changes. A table of a thousand live numbers updates in about half the time.

## 0.12.3 — Text recolored in place

- When a patch changes only a glyph run's color (a theme toggled, a hovered link), the GPU renderer rewrites the
  color of the run's instances instead of building them again: no glyph is snapped or looked up in the atlas.
  Restyling the bench's dashboard takes about a fifth less time.
- The Profile workflow lists the hottest source lines with full paths, inlined code at the line it came from.

## 0.12.2 — Shared styles

- An element that matches the same rules as one styled before it, under the same parent style, with no `style`
  attribute or presentation attributes, takes that element's computed style instead of cascading its own: siblings
  and cousins in lists, grids and tables share one style. Restyling a page (a theme toggled) takes about half the
  time it did, and a first frame less.

## 0.12.1 — Fast hashing

- Sprig's own maps (atoms, the cascade's rule indices and `var()`s, the text cache, glyph and mask atlases) hash
  with a multiply-and-add hasher from the new `sprig-hash` crate instead of the standard library's, which is
  several times the cost per key and guards against inputs chosen to collide that Sprig's keys never are.

## 0.12.0 — Uploads in memory kept

- `prepare`, `patch` and `set_view` stage what they write in memory the renderer keeps from frame to frame, and
  `render` records the copies into its encoder first, instead of each write staging through a new buffer of its
  own. A frame's uploads allocate less and touch no fresh memory.
- `render`, `render_with`, `capture` and `capture_with` take `&mut self`; `set_view` no longer takes the queue.
  `record_uploads` records the staged copies into an encoder for a host that submits them apart from drawing.
- The bench submits each Sprig frame outside its timing, as a host does every frame: before, uploads piled up
  unsubmitted from frame to frame, which made the upload-heavy scenes look slower and the light ones faster than
  they are.
- The Profile workflow annotates the hottest functions by source line.

## 0.11.2 — A box tree of Sprig's own

- Layout keeps its boxes in flat arrays with every node's children in one list, instead of taffy's tree of maps
  and per-node lists, and a rebuild clears and fills the arrays again: building a page allocates less, and a
  rebuild after a change allocates almost nothing for its boxes.
- The bench takes `--library` and `--repeat`, and a Profile workflow samples the bench scenes with perf on a
  runner and reports the hottest functions.

## 0.11.1 — Lighter first frames

- Measuring text keeps one paragraph to lay out into for its sizes, a paragraph wrapped at a new width fills the
  layout it replaces, a text leaf remembers its sizes without a list, and the paint index finds a node's text in
  one sorted list: the first frame of a page allocates about a seventh less.
## 0.11.0 — Svg text

- **Svg text:** `text` and `tspan` draw, at `x`, `y`, `dx` and `dy` (the first of a list), in the page's fonts:
  `font-family`, `font-size` (a bare number is user units), `font-weight` and `font-style`, as properties or
  presentation attributes. `text-anchor` places each chunk; `dominant-baseline` (`auto`, `middle`, `central`,
  `hanging`, `text-top`, `text-bottom`) sets it on its `y`. White space collapses as in SVG.
- Text filled with a color, in a drawing that's only moved and scaled, is glyph runs from the atlas, as crisp as
  the page's text; text in a gradient, stroked, or turned draws its glyphs' outlines. Clip paths, masks, `use` and
  `objectBoundingBox` gradients take its bounds.
- Changing the text in an svg repaints the svg in place, instead of laying out the page again.
- `sprig_paint::build`, `build_indexed`, `rebuild` and `patch` take the text engine as `&mut`, to shape svg text.
- `examples/text.html` shows badges, a chart's labels and a title in svg text.

## 0.10.3 — Hover without allocating

- `set_hovered` walks the old and new hover chains instead of collecting them, and a layout update keeps its
  list of changed text, so moving the hover over a page of buttons allocates about a fifth of what it did.

## 0.10.2 — Restyles that keep their work

- A restyle keeps its lists and its resolved `var()`s for the next, and an element whose custom properties are
  back to a set it had (a theme toggled back) shares that set, so its `var()`s aren't substituted and parsed
  again: toggling a theme on a page allocates almost nothing once it has been both ways.
- `restyle_into` restyles into a list the caller keeps.

## 0.10.1 — Restyles in place

- A restyle writes a changed style into the element's old one when nothing else holds it, and a patch writes
  glyph runs into the display list's runs in place, so a steady restyle allocates about a tenth of what it did.
- `StyleChange` is now `{ node, layout }`: whether layout has to take the change in, worked out during the
  restyle. `Styles::recycle` is gone (there's nothing to hand back), and `affects_layout` lives in
  `sprig_style::computed` (sprig-layout still re-exports it).

## 0.10.0 — Masks

- **Svg masks:** `mask="url(#id)"` (or the `mask` property) on an svg element draws it through a `mask` element:
  by luminance, or alpha with `mask-type`, in its region (`maskUnits`, `x`, `y`, `width`, `height`, by default
  -10% to 120% of the element's bounds), with `maskContentUnits`.
- **Box masks:** `mask` and `mask-image` on a box, with a linear or radial gradient (its alpha masks the border
  box) or `url(#id)` of an svg `mask`, in the border box's pixels. What a mask draws and what it masks repaint in
  place; a mask that changes kind or region rebuilds.
- A group's and a use's bounds are the union of what they draw, so a basic-shape `clip-path`, an
  `objectBoundingBox` clip path and an `objectBoundingBox` mask work on them.
- A `<lottie>` is clipped to its composition's frame, as web players clip it.
- The GPU renderer's mask passes cover their clip, so a patch can move what's inside a Lottie track matte, and
  its atlas grows past 2048 texels when a page fills more than half of it (a page at 2x could overflow it).
- `examples/clips.html` shows box and svg masks.

## 0.9.2 — Lottie track mattes

- **Lottie track mattes** mask the layer they're set on by the layer above it (or the one `tp` names): alpha,
  inverted alpha, luma and inverted luma. The matte layer is drawn only as the mask.
- **Content masks:** `Cmd::PushMask { luminance, inverted }`, `Cmd::MaskContent` and `Cmd::PopMask` draw a mask
  and then what it masks, each into a layer of its own, and composite the second through the first. The CPU
  reference and the GPU renderer agree; `cpu::mask_value` is how much a mask pixel shows.
- `reveal.json` in `examples/clips.html` adds a sweeping shine under an alpha matte and a luma-matte vignette.

## 0.9.1 — Lottie masks

- **Lottie layer masks** clip their layers: add, subtract, intersect, lighten, darken and difference, inverted or
  not, with animated paths and opacity. Expansion and feathering are reported and left out.
- A clip path's parts combine in order: `ClipPart` holds a shape with its `ClipOp` (union, subtract, intersect,
  difference), whether it's inverted, and its opacity.
- The GPU renderer patches a mask clip that changed in place, rebuilding just what's inside it, so an animated
  mask is a paint-only update there too.
- `examples/clips.html` plays a masked animation, `reveal.json`.

## 0.9.0 — Clip paths and use

- **`clip-path`** on boxes and svg elements: `inset()` and `circle()` (on a box, exact rounded-rectangle clips),
  `ellipse()`, `polygon()` and `path()` with their fill rules, and `url(#id)` of an svg `clipPath`
  (`clipPathUnits`, `transform`, `clip-rule`, the union of its shapes and of the shapes its uses draw). A clip
  turns and scales with what it clips; the CPU and GPU sample the same coverage mask (`Cmd::PushClipPath`).
- **`use` and `symbol`:** a use draws the element its `href` names, moved by `x` and `y`, and what that element
  doesn't set itself it inherits from the use, `currentColor` included; a symbol draws in a viewport the use's
  size, fitted by its `viewBox`. Uses nest up to eight deep.
- **Nested `svg` viewports** draw in their own `x`, `y`, `width` and `height`, through their `viewBox`, clipped.
- **Group opacity is a layer** when the group draws more than one shape, so where they overlap isn't darker.
- Fixed: changing something in one svg (a gradient's stops, a symbol, a clip path) didn't repaint other svgs and
  boxes that draw it. The paint index notes those boxes (`PaintIndex::readers`) and a change in any svg repaints
  them.
- `Path::transformed`, `vector::clip_key`, and `cpu::clip_mask` for a clip's coverage.
- A new example, `clips.html`.

## 0.8.1 — Pooled animation frames

- **Animation frames reuse their memory.** Drawing a Lottie frame keeps its working lists, spare paths and
  flattened outlines between frames (`lottie::Scratch`, `Animation::draw_with`), builds static shapes, solid
  layers and fixed gradient stops once at parse, and writes geometry straight into reused paths. A grid of 100
  animated spinners went from 1,681 allocations a frame to 39.
- Patches and updates keep their lists too: `patch`'s edits and changed ranges, `Document::update`'s change queues
  and node lists, and the GPU renderer's patched instances and write ranges.
- `vector::Polylines` holds polylines in one buffer. `flatten`, `dash` and `stroke` read and write it in place of
  a vector per polyline; `PathBuilder::reuse`, `finish_into` and `reserve` refill a path's memory.
- Fixed: a patch that fell back to a rebuild dropped its spare glyph runs and command memory.
- The bench has a Spinners scene.

## 0.8.0 — Lottie

- **`<lottie src="file.json">`** plays a Lottie (Bodymovin) animation, fitted and centered in its box, sized like
  an svg. `loop` repeats it; without it, it holds its last frame. Drawn: shape layers (paths, rectangles,
  ellipses, stars and polygons, groups with transforms), fills (nonzero, even-odd), strokes with caps, joins and
  dashes, linear and radial gradient fills and strokes (highlight focal points, separate alpha stops), trim
  paths (together or one by one), solid and null layers, precomps with time remapping, parenting, anchor,
  position (joined or split), scale, rotation, skew and opacity, with Bézier easing, holds and curved motion
  paths. What isn't drawn is a `lottie-unsupported` warning naming it.
- **A document clock:** `Document::set_time` moves it, `update` repaints the animations whose frame moved as a
  paint-only patch, and `is_animating` says whether to keep drawing. `sprig view` plays animations;
  `sprig render --time S` draws any moment.
- `Document::set_animation` loads an animation from JSON; `Document::open` loads the files `lottie` elements name,
  and `sprig view` reloads when one changes.
- `sprig_dom::json::parse` reads JSON. `sprig_paint::lottie::Animation` parses and draws animations outside a
  page; `build_indexed`, `rebuild` and `patch` take a `Media` (loaded animations and the time).
- `PathGradient::linear` and `PathGradient::radial` build gradients from their geometry, for svg and Lottie alike.
- `examples/loader.html` shows one animation at three sizes.

## 0.7.2 — SVG gradients

- **`linearGradient` and `radialGradient`**, painted with `fill="url(#id)"` or `stroke="url(#id)"` (also from
  CSS), with an optional fallback color. `gradientUnits` (bounding box or user space), `gradientTransform`,
  `spreadMethod` (`pad`, `reflect`, `repeat`), focal points, and `href` chains that pass on stops and attributes.
  `stop` takes `offset`, `stop-color` (`currentColor` too) and `stop-opacity`, as attributes or CSS, so a hover
  rule can recolor a gradient with a paint-only patch.
- `defs` holds them undrawn. A missing gradient paints the fallback, or nothing; one stop paints solid.
- `Cmd::Path` takes a `Brush` (a color or a `PathGradient`) in place of a color. Both renderers evaluate the
  gradient per pixel through the same matrix, so they agree at any transform.

## 0.7.1 — Dashed strokes

- **`stroke-dasharray` and `stroke-dashoffset`**, as CSS properties and presentation attributes: lengths with
  commas or spaces, odd counts repeated, a negative offset counting back. The pattern starts again on each
  subpath, a closed one's last dash joins its first, and a zero-length dash with round or square caps is a dot.
  Up to eight lengths (four written, doubled) are kept.
- `sprig_paint::vector::Dash` and `dash()` cut flattened polylines into dashes; `Stroke` has a `dash`.

## 0.7.0 — Transforms

- **`transform`** with `translate`, `scale`, `rotate`, `skew`, their X and Y forms and `matrix()`, and
  **`transform-origin`** (keywords, lengths and percentages). Everything a box paints, its children included,
  turns with it.
- **Both renderers draw in each item's own coordinates**: backgrounds, gradients, borders and dashes, shadows,
  clips and rounded corners stay exact and antialiased at any angle. A transform that only moves keeps exact
  coverage, and glyph and path masks are filtered through the transform. The CPU and GPU agree to within three
  levels per channel.
- **Changing a transform patches in place:** on the GPU it rewrites one 64-byte record (and those nested in it),
  however much is inside. Gaining or losing a transform rebuilds the list.
- **Hit testing follows transforms**, so a turned button is hit where it's drawn.
- `Cmd::PushTransform` and `Cmd::PopTransform` are new; `sprig_paint::box_transform` gives a box's matrix and
  `sprig_paint::vector` gained `invert`, `is_translation` and `bounds`.

## 0.6.1 — Svg paint is CSS

- **`fill`, `fill-rule`, `fill-opacity`, `stroke`, `stroke-width`, `stroke-linecap`, `stroke-linejoin`,
  `stroke-miterlimit` and `stroke-opacity` are CSS properties**, inherited, as in SVG: a style sheet can paint
  icons (`svg { fill: currentColor }`, `.icon:hover path { stroke: red }`), and a change is a paint-only patch.
  `stroke-width` takes a bare number, in user units.
- **Presentation attributes cascade** as declarations below every author rule, so CSS beats an attribute and an
  attribute beats inheritance. One that doesn't parse is ignored, as in SVG. `opacity` is one of them.
- The svg properties share one block per style until an element sets one, so styles stay the same size for
  pages without svg.

## 0.6.0 — Vector drawing

- **Inline `<svg>`**, with `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon` and `g`. All of SVG's
  path data is read (arcs, smooth curves, relative and packed forms); `viewBox` and `preserveAspectRatio` fit the
  drawing to the svg's content box; `fill`, `fill-rule`, `stroke`, `stroke-width`, `stroke-linecap`,
  `stroke-linejoin`, `stroke-miterlimit`, the opacities and `transform` work as in SVG, inherited through
  groups, and `currentColor` is the shape's CSS `color`, so `:hover` recolors an icon.
- **An svg is sized like an image:** by CSS, then its `width` and `height` attributes, with its viewBox's ratio
  for a missing side, and 300 by 150 with nothing to go on. It clips its drawing (`overflow: hidden`), as
  browsers do.
- **A new `Cmd::Path`** draws a path, filled or stroked, through a transform. Strokes are outlined in-house
  (miter, round and bevel joins; butt, round and square caps); the outline fills with the glyph rasterizer, and
  the GPU draws the cached mask from the glyph atlas as one instance. The CPU and GPU agree to within one level
  per channel. `sprig_paint::vector` has the path model, the parsers, flattening and the stroker.
- **Changes inside an svg patch in place:** an attribute or a restyled shape repaints the svg's commands, and its
  `width`, `height` or `viewBox` lays it out again. `Document::set_attr` keeps names lowercase, as markup does,
  so `viewBox` and `viewbox` are one attribute.
- **`aspect-ratio` no longer overrides a given height.** With both `width` and `height` set, CSS ignores the
  ratio; taffy stretched the height to it.
- The dashboard example has a sparkline.

## 0.5.6 — Buttons are one layout node

- **A flex row whose only item would be its text is laid out as that text**, as a block of text already was:
  one taffy node measured inside the box, its text placed where flex layout would put it (`justify-content`
  start, center or end; `align-items` stretch, start, center or end). Buttons, chips and centered captions skip
  the flex algorithm and its allocations. A test lays 700 variants out both ways.
- **Labels too long for a `fit-content` box wrap in the space it has**, as CSS says, where the box used to grow
  to the label's whole width and overflow its container. That includes buttons.
- On the benchmark, a resize allocates 1.6k times a frame instead of 4.6k, and a cold start 111k instead of
  127k.

## 0.5.5 — Restyled elements reuse their old styles

- **`Styles::recycle` takes back a restyle's changes** once they're read, and keeps the old styles nothing else
  holds; the next restyle writes changed styles into them instead of allocating. `Document::update` hands
  them back.
- On the benchmark, a theme switch over 6,000 elements allocates 1.2k times a frame instead of 7.2k.

## 0.5.4 — Glyph runs are filled again

- **Paint keeps the glyph runs it replaces** and fills them for the next ones. `patch` takes the `PaintIndex`
  mutably to keep them, and the new `sprig_paint::rebuild` builds a list again over the old one and its index,
  reusing their memory. `Document::update` uses it when a change can't be patched.
- On the benchmark, 1,000 live numbers allocate 243 times a frame instead of 1.2k, a theme switch 7.2k instead
  of 10.7k, and a resize 4.6k instead of 13.6k. Pixels are the same as before.

## 0.5.3 — Layout reads out into the last pass's memory

- **A box's children are a run of one shared item list**: `BoxLayout::children` is a range, read with
  `LayoutResult::children(box)`, and the top-level items are `LayoutResult::root()`.
- **`Layouter::recycle` takes back a result that's done with**, and the next pass fills its buffers instead of
  allocating. `Document::update` hands back each replaced layout.
- On the benchmark, 1,000 live numbers allocate 1.2k times a frame instead of 2.2k, and a resize 13.6k instead of
  19.6k.

## 0.5.2 — Shaping and inline text reuse their memory

- **Dropped shaping-cache entries and replaced leaf contents are filled again** instead of freed: their text, run
  and glyph buffers, and their paragraphs once the last layout that shared them lets go (by the next pass).
- On the benchmark, 1,000 live numbers allocate 2.2k times a frame instead of 11k.

## 0.5.1 — Aligned text without a copy

- **Centered and right-aligned text is aligned as it's painted**, not by copying its paragraph out of the shaping
  cache: `TextLayout` carries the alignment still to apply and its width (`TextLayout::shift`), and the new
  `TextEngine::layout_unaligned` returns the cached paragraph as it is. Pixels are the same as before.
- On the benchmark, 1,000 right-aligned live numbers allocate 11k times a frame instead of 14k.

## 0.5.0 — Your engine draws between Sprig's UI

- **`<canvas>` is where the host draws.** A canvas paints a new `Cmd::Host` at its content box, in paint order, and
  `Renderer::render_with` calls the host there with the command encoder, the target, the canvas's viewport and a
  scissor (`HostDraw`), then draws the rest of the page over it. A game draws its UI, then its forward-rendered
  scene, then a HUD on top, in one frame, with its own pipelines and depth buffer.
- A rectangular canvas is drawn straight into the target (one render pass break, no copy) and moves with no
  upload. A rounded one, or one in a rounded clip, gets a texture that Sprig composites with antialiased corners,
  and one in an opacity layer is drawn into the layer, so the opacity applies.
- **The CPU reference draws canvases too:** `sprig_paint::cpu::render_with` asks the host for an image of each
  canvas's pixels. The GPU parity test checks a host's drawing in plain, rounded, clipped, faded and moved
  canvases.
- A canvas is a block, 300 by 150 unless styled, and its children are fallback content that isn't rendered.
- Layer textures now use the renderer's target format, so a host sees one format everywhere.
- `Renderer::capture_with` captures with a host; the `engine_canvas` example draws a scene between a menu and a
  HUD.

## 0.4.2 — A box of text is its text

- **A block whose only content is one run of inline text** (a label, a `<span>` in a flex row, a grid cell, a
  button) is laid out as that text's leaf: taffy measures the text directly inside the element's padding and
  border, instead of laying out a block around an anonymous leaf. Layouts are the same as before, with a node
  fewer per such element and no block layout pass for it.
- On the benchmark, 1,000 live numbers allocate 14k times a frame instead of 19k, a resize 20k instead of 23k,
  and a cold start 133k instead of 145k.

## 0.4.1 — Shaping allocates less

- **Glyphux 0.5.1**, whose paragraph layout keeps its working memory between calls, reuses a one-line
  paragraph's measured glyphs instead of shaping it again, and skips the bidi algorithm for text without
  right-to-left characters.
- **The text engine reuses its buffers too**: a paragraph's font lists live on the stack, and its spans and
  Glyphux's layout are kept between paragraphs, so laying out new text allocates only what the result keeps.
- On the benchmark, 1,000 live numbers allocate 19k times a frame instead of 45k, and a cold start 145k times
  instead of 334k.

## 0.4.0 — Geometry changes patch

- **What moves is patched, not rebuilt.** After a relayout, `Document::update` compares the new layout with the
  old one; when the page has the same boxes and texts and fewer than half of them moved, it repaints only the
  restyled and moved ones and returns `Damage::Paint`. A live number that changes width, or a row that grows near
  the bottom of a list, no longer rebuilds the display list or uploads all of it.
- **`sprig_paint::patch` takes the texts whose layout changed** (a new `texts` argument), repaints moved boxes,
  updates the list's page size, and refuses (returning `None`) when a box's clip moved.
- **Glyph runs have room to grow on the GPU.** Each glyph run gets a quarter more instances than it draws, unused
  ones draw nothing, and `Renderer::patch` takes a page that grew or shrank, so a counter that gains a digit is
  still patched in place.
- On the benchmark's 1,000 live numbers, each frame now uploads 0.76 MB instead of 3.8 MB; a theme switch
  allocates 10.7k times instead of 18k.

## 0.3.0 — Incremental updates and the benchmark

- **Live documents update in place.** `Document::update` brings the live frame up to date with what changed since
  the last one and returns the `Damage`: `None`, `Paint` (the display list's command ranges that changed) or
  `Full`. Changes restyle only the subtrees they can reach (a class or state tested from an ancestor restyles
  below it), layout keeps its taffy tree and text leaves and updates only the nodes that changed, and a change
  that moves nothing rewrites just its commands in place.
- **Mutations:** `Document::set_class`, `set_attr`, `set_text`, `set_state`, `set_hovered`, and `hit_test`, which
  finds the innermost box under a point (respecting `pointer-events` and `visibility`). `current`,
  `current_with_engine` and `element_by_id` read the live document.
- **The GPU renderer patches.** `Renderer::patch` rewrites only the instances of the commands a paint-only change
  touched, falling back to `prepare` when their count changes; it matches the CPU reference pixel for pixel.
  `Renderer::capture` reads a frame back and `Renderer::uploaded` reports the bytes the last upload wrote.
- **Hover and active in `sprig view`**: the pointer hovers the element under it and its ancestors, and the left
  button presses them. The dashboard example has hover styles to show it.
- **Text is shaped once.** The text engine keeps every paragraph's layout and reuses it at any width it fits in,
  aligned any way (`TextEngine::measure`, `layout_shared` and `trim`); `Paragraph` no longer has a `width`.
- **Layout persists:** `sprig_layout::Layouter` keeps the tree between passes, and `TextLayout` shares its text and
  styles (`InlineText`) and its paragraph through `Arc`s.
- **The cascade allocates far less**: the initial style is shared, and a `var()` declaration is substituted and
  parsed once per set of custom properties instead of once per element.
- **The benchmark workspace (`bench/`)** runs the same scenes in Sprig, Dear ImGui and egui on CI runners: idle,
  hover, live numbers, restyle, resize and cold start, with CPU time, allocations and bytes per frame. Since
  0.2.0, allocations per frame on its 10,500-node dashboard fell from 694k to 23k for a resize, from 153k to 18k
  for a theme switch, and from 872k to 334k for a cold start; 1,000 live numbers went from 157k to 46k.

## 0.2.0 — The GPU renderer and a live window

- **GPU renderer (`sprig-wgpu`).** Display lists draw on wgpu, native or WebGPU, as one instanced quad per
  fill, border, shadow or glyph, with the CPU reference renderer's analytic coverage in the shader. Gradients,
  per-side and dashed borders, outer and inset shadows, rounded clips and nested opacity layers (rendered into
  textures sized to their content) all match the reference to within rounding, and a test renders every example
  and a page of every item kind both ways to keep it so. Glyphs are rasterized once into an atlas texture. Each
  item is a 96-byte record with room for the transform and animation indices to come.
- **`sprig view`** opens a page in a window, drawn on the GPU, and reloads it when the page or a style sheet it
  links to changes. A version with errors is reported and the window keeps the last one without. It draws only
  when something changed, and scrolling (the mouse wheel) is one uniform write, not a new upload.
- **`sprig render --gpu`** renders with the GPU renderer instead of the CPU reference.
- **For hosts:** `Document::engine_mut` (for rasterizing glyphs) and `Document::linked_files` (what to watch).

## 0.1.0 — Sprig: the headless pipeline (M0)

The first version: an HTML and CSS subset in, a PNG out, and a diagnostic for everything in between.

- **Markup.** A strict HTML-shaped parser: lowercase tags, closed elements, quoted attributes, entities, comments,
  `<style>`, `<link rel="stylesheet">` and `style` attributes. Every problem is a diagnostic with a code and a span,
  and unknown elements and attributes suggest the nearest real one.
- **CSS.** A tokenizer, style sheets, selectors (type, class, id, attribute, compound, descendant, child and nine
  pseudo-classes), and a rule-indexed cascade with inheritance, custom properties and `var()`. 97 properties parse
  to typed computed values, and shorthands expand. Planned properties warn with their milestone, and
  unsupported ones say why.
- **Layout.** Block, flex and grid through taffy, with text measured by shaping: whitespace collapsing, `<br>`,
  `white-space`, `text-align`, `line-height`, and min- and max-content sizes.
- **Text.** Glyphux shaping and line breaking, with Inter 4.1 built in (variable weight, upright and italic; Latin,
  Greek, punctuation, arrows and symbols). Hosts register their own fonts by family name.
- **Paint.** A display list of rounded-rect fills (solid colors, linear and radial gradients), per-side borders
  (solid, dashed), outer and inset box shadows, glyph runs, clips and opacity layers. The root's or body's
  background becomes the canvas. The CPU reference renderer draws the list with analytic coverage.
- **The `sprig` command:** `render` to PNG at any scale, `check` with text or JSON diagnostics, `dump` of the
  laid-out boxes, and `spec`, the supported subset as JSON.

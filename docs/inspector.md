# Inspecting a Sprig page

Development samples open the separate inspector document with **Ctrl+Shift+W**. It opens picking: point at the
page, and the element under the pointer is selected as the pointer moves, with its box outlined and its line in the
outline shown, without the page seeing the hover. A click keeps it and stops picking; Escape stops picking and keeps
what was last pointed at, and **Pick** starts again. Escape again, or the panel's **Close** button, closes the
inspector.

Picks find what takes the pointer, as a click would. **Painted** picks what's drawn instead, so labels, badges and
overlays with `pointer-events: none` can be picked too (`Reflector::set_pick_painted`, and `Document::painted_at`
for the point test itself).

**Focus** makes the selection follow the page's keyboard focus: each time focus moves, the element it moved to is
picked, so Tab and the arrow keys can be watched walking the page. A pick in between holds until focus moves again
(`Reflector::set_follow_focus`).

Under the element's size, the details say what it is right now, in words: `focused` or `focusable`, `hovered`,
`disabled`, `hidden` or `not displayed`, `clips`, and `passes the pointer` for `pointer-events: none`
(`Details::state`).

The outline is a tree. A row's arrow closes and opens what's in it, and picking an element opens the rows it's
in. The arrow keys walk it: Up and Down move the selection, Left closes a row or goes out to the one it's in,
and Right opens a row or goes into it. The filter box above it keeps the rows whose element or code line holds
what's typed (`button`, `#save`, `editor.rs:243`), with the rows they're in dimmed around them. Hosts set the
same from code with `Reflector::set_open` and `set_filter`, and read the rows shown with `rows`.
Pointing at a row outlines its element on the page, dashed, without picking it, so the page can be searched from
the tree as well as the tree from the page (`Reflector::pointed` says which).

On a UI built in code, **Widgets only** shows just the widgets the code built, nested as they are in each other
(a window, the group in it, the checkbox in that), and leaves out the elements each widget is made of. A pick
then selects the widget under the pointer, not the label or icon inside it. `Reflector::set_widgets_only` turns
it on from code. The button shows when the page has code sites.

The panel opens docked down the right edge. Drag its title bar, or press **Float**, and it comes off as a window
over the page: moved by its bar, sized by its bottom-right corner, kept where its bar can be grabbed when the
screen shrinks, and docked again with **Dock**. Outside the window, the page takes input as usual. Hosts read
and set where it is with `InspectorPanel::place` and `set_place`, and close it when `take_close_request` says
Close was pressed; Sprig's window, `sprig record` and the C API already do. The tree, current attributes/computed properties, original markup locations,
diagnostics and bounded event history are described in [the design](design.md#inspector-and-standards-completion).
The history includes transition Run/Start/End/Cancel with property, pseudo-element and active elapsed time;
see [transition notifications](transition-events.md) for timing, removal and the longhand names and rendering limits.

## Where code built a widget

A UI built in code says which line built each widget, as markup says where each element was authored. The
outline shows a widget's file and line beside it, and the details say `Built at examples/editor.rs:243:16`; for
a part of a widget (a label, a slider's rail) they say which widget it's part of, and they list the containers
around it with their lines: `In nav.sp-menubar (editor.rs:242:12) › div.sp-app (editor.rs:219:12)`.

- **Rust** records it for you: immediate-mode widgets (`sprig::im`), retained widgets (`sprig::widgets`) and
  the `ui!` macro are `#[track_caller]`, so the line is where the app called the widget, or the widget's own
  name in `ui!`, never a line inside Sprig. `Ui::site` gives the next immediate-mode widget a site of your own
  (for a wrapper whose callers should be named instead), and `Document::set_site` any node, with
  `CodeSite::caller()` in a `#[track_caller]` function.
- **C** says it with `SPRIG_HERE`, which is `__FILE__`, `__LINE__` and `__func__`: `SPRIG_UI_SITE(ui);` before a
  widget, or `sprig_ui_site(ui, SPRIG_HERE)`. C++20 has `sprig_site()`, from `std::source_location`, with the
  column too. `sprig_document_set_site(doc, node, SPRIG_HERE)` marks any node, and `sprig_document_site`
  reads one back. A widget built from C without a site records none (not the binding's line in Rust), and shows
  as part of the nearest container that has one.

Sites cost nothing on pages that don't set them. A site is kept once however many nodes it built, and copies
keep their original's.

Click the **Built at** line, or the **Authored at** line of markup from a file, to open it in your editor at that
line and column. Sprig's window (`sprig view` and apps with the `inspector` feature) runs the command in
`SPRIG_EDITOR`, its `{file}`, `{line}` and `{column}` filled in, and VS Code's `code -g {file}:{line}:{column}` when
it's unset: `SPRIG_EDITOR="rider --line {line} {file}"` or `"subl {file}:{line}:{column}"` for others. A relative
file (Rust's `file!()` is relative to the workspace) is found from where the app was started. Hosts of their own
take the click with `InspectorPanel::take_open_request` and open it with `sprig::reflector::open_in_editor` or a
way of their own; C hosts call `sprig_document_inspector_take_source` after each update.

## Explaining the base cascade

Open **Cascade** after selecting an element. It stays inactive while collapsed. The view shows matched,
expanded longhands, including the typed value produced after `var()` substitution. Each declaration says:

- **Selected:** the last surviving declaration for that longhand in this element's base cascade.
- **Overridden:** another surviving declaration replaces it.
- **Rollback resolution:** the shared `revert`/`revert-layer` pass removed it. This includes rollback directives
  and declarations eliminated while choosing the lower-origin/layer value, not just overridden declarations.

Rows include origin, importance, the most specific matching selector's `(IDs, classes, types)` tuple, named or
anonymous layer path, original stylesheet location and a bounded rule/declaration excerpt. Inline styles and
SVG/HTML presentation hints show current parsed values. They deliberately do not claim that an old markup
offset still points at a runtime-edited attribute.

**Show ancestors** includes ancestors' own cascades, so inherited values and custom properties can be followed.
Not every property in that view inherits. **Show defaults** includes user-agent declarations. Neither view
invents a declaration for an initial or implicitly inherited value. Pseudo-element inspection uses the authored
owner's cascade, including `::before::marker` and `::after::marker`.

Enter a longhand such as `color`, `width` or `--accent` in **Property** to follow just that property's
inheritance path. Links run from the selected box to its source and select that box in the inspector.
This view includes the necessary ancestors and user-agent defaults regardless of the two list toggles.
It stops at a selected declaration, an explicit reset or the document root. Implicit inheritance, `inherit`,
`unset`, `color:currentColor`, rollback and invalid-variable fallbacks use the actual base cascade results.
Custom property names are case-sensitive; ordinary property names and aliases are normalized. Clear the
field to return to the full declaration list. Multi-property shorthands must be inspected as longhands.

The view refreshes with inspected-page changes and selection, or with **Refresh cascade**. Explicit refresh also
works after a change that produced no rendering damage, and can inspect pending edits before the page updates.
The visible lists are limited to 200 declarations and 200 ancestor links with bounded excerpts;
the report API returns every record and step.

## Inspecting live motion

Open **Motion** to see the selected box's named animation clocks, retained property tracks and custom-effect
parameter transitions. It stays inactive while collapsed. The view refreshes at the page clock, including
frames that need no style/layout/paint update, and has an explicit **Refresh motion** button.

Named clocks show delay, elapsed time, iteration, direction, pause/fill state and easing. Property tracks show
the sampled value, progress and resolved keyframe stops, or the actual transition endpoints after interruption.
Keyframe rules include their source file, line, column and bounded excerpt. Sources are captured when styles
are applied, so replacing a stylesheet without updating cannot mislabel the running tracks. Generated boxes
identify their authored owner and pseudo-element, including nested markers. A clock can remain after its
tracks end or be present without any applicable winning property; the panel does not infer a unique reason.

Unlike Cascade's pending-style replay, Motion describes the **last applied state**. It does not advance time,
pause playback, consume events or modify the inspected page. Samples use document coordinates before final
renderer transforms/compositing. Inherited paint-track consumers are not traced.
The panel shows up to 200 entries of each kind and 16 stops per property, with
bounded values; the report API returns all entries and stops.

While Motion is open, the selection also captures new paint transitions and custom-effect parameter ramps.
It retains the applied before/after base declarations, their inheritance paths, stylesheet locations,
inline values and after-style timing declarations, alongside the actual interrupted endpoints. Later edits
cannot rewrite these snapshots. The first subsequent update establishes a baseline; a transition created
in that update explicitly has no captured before source. Already-running tracks are never backfilled from
today's declarations. Closing Motion, changing selection or closing the inspector releases this observer.
The panel shows the latest eight of at most 32 retained records and reports discarded older records.
This bounds record count, not source bytes: declaration snapshots can include the selected element's ancestry.
Clock-only updates reuse the base snapshot. Applied restyles replay the selected ancestry only while observed.

## Why a frame cost what it did

Open **Frame** and press **Capture frame**: the page's next update records what it touched, and the frame it makes
is captured. The capture is the frame by value: its display list with glyph outlines and images, the element each
command draws for (its `tag#id.class` label, path, the line that made it, and the declarations that styled what
it draws, with their sites), the frame history, and every instance the GPU renderer draws, in order. Nothing in it
points into the page, so it explains the frame after the page has moved on, and **Save** writes it to a
`.sprigcap` file (in `SPRIG_CAPTURE_DIR`, or the working folder) to open later with `sprig capture`.

The section shows, top down:

- **What the CPU did and why.** The update's stage times; its paint path (none, scroll, patch, splice, reshape,
  rebuild or full) and the named reason for a fallback, with what avoids it where something does (`the
  viewport changed size and styles depend on it (vw, vh, a media query)`); how many elements were restyled and by
  what (a class, a state, other), laid out, repainted, scrolled and moved, and each restyle's cause; what the
  renderer did (patched, spliced, rebuilt and why, the bytes uploaded) when the host reports it; and the frame
  history's paths with its slowest update.
- **Findings**, costliest first, each phrased as what to change: a clip that trims nothing, a draw hidden under a
  later opaque one, an offscreen layer drawn again every frame though nothing in it changed (for a 3D transform's
  projected layer, a question whether the perspective is needed), a mostly transparent gradient over much of the
  frame (one per element, its layers summed), a shadow whose blur spreads far past its box, full rebuilds and why,
  text laid out every frame, and regions shaded many times over. What the renderer already skips costs nothing and
  isn't found: plain clips the shader passes over, the clips around a draw when each holds all of it (the vertex
  stage then tests none), draws hidden under a big opaque rectangle, and layers it keeps while nothing in them
  changes; the summary counts them, and the draw list marks those draws hidden or kept. A finding's button jumps
  to its first draw.
- **Playback.** The frame drawn again by the CPU renderer from the capture alone, up to a draw, with that draw
  outlined in magenta (and on the page). The slider plays it back; Previous and Next step a draw; the list shows
  the draws in order or **By cost**; **Select its element** selects the draw's element in the outline if it's
  still in the page. **Overdraw** shows the heat map of how many times each pixel is shaded instead.
- **The draw.** Its kind, call and pass, quad, fragments and estimated cost; its color; each clip it's tested
  against, and which of them trim nothing; the element it's for and the declarations that styled it.
- **The pixel.** Pick a point of the page, and every draw whose quad takes in that pixel is listed bottom to top,
  with the pixel before and after it, how much of it the draw covered, and its cost.

Costs are counted, not timed: a draw's fragments weighed by what the shader does for its kind, with each clip it
tests, gradient stop it reads and blur tap it takes adding to it, in plain fill fragments. They rank draws and
findings; `sprig capture --gpu-time` times the captured frame on a GPU, and says what each part really takes:

- the frame at the fastest clock the GPU ran it at, the middle of the runs as they came, and its ratio to a fixed
  reference drawn in the same submission (GPUs, integrated ones most, change clock speed from run to run; the
  ratio holds still, and compares machines);
- each render pass: the frame's target, each layer target and each backdrop filter pass, with the element it's for;
- each kind of draw, and each top finding, by taking its draws out and timing the rest against the whole, run
  by run in turns, with "within noise" when the difference is. Draws that composite a group (a filter's, a
  layer's, a mask's) can't be taken out alone, and overdraw isn't timed this way: its passes say what it costs.

A sample's canvases (the app's own drawing, such as a game world) are left empty in a capture; what's timed is
Sprig's drawing over them.

From code, `FrameCapture::next_frame(&mut doc, viewport, scale)` runs the next update and captures it, or
`FrameCapture::current(&mut doc, scale)` the last (after `Document::record_update_detail` for what it touched);
`summary`, `findings`, `describe_draw`, `replay`, `pixel_stack` and `overdraw` read it, and `save`/`load` keep it.
Documents keep the last 240 frames' summaries whether the inspector is open or not (`Document::frame_history`;
`set_frame_history(false)` turns it off): a fixed ring, filled in place, with no allocation per frame once full.
C hosts call `sprig_document_capture_next_frame` before an update and `sprig_document_save_frame_capture` after it.

## Report API and shipping builds

Enable `sprig-ui`'s `inspect` feature for `Document::inspect_cascade(node, viewport)`. It works without a window,
GPU, widgets or event tracing. `reflector` enables it automatically. Use the live frame's viewport to compare
its styles, or supply a viewport to inspect a page before its first update.

The report owns the selected base style, ancestor/pseudo declaration records and replay diagnostics. Source IDs
and node IDs belong to the inspected document. The replay clones its atom table, builds a matching rule index
for the requested media environment, and styles only the required ancestor path using the same matcher,
variable resolver, priority and rollback passes as rendering. It does not update layout, paint, input state,
event logs, sources or the live style store. It retains no history on ordinary styled elements.

`report.property("color")` returns a `PropertyTrace`, or `None` for an unknown/unsupported property or a
shorthand with multiple longhands. Each step identifies an authored owner and pseudo-element, an optional
index into `report.declarations`, and `Declared`, `Inherited` or `Initial` defaulting. `trace.initial` also
reports inheritance past the root. The query uses the owned report, so it needs no live page or second replay.

The same `inspect` feature exposes `Document::inspect_motion(node) -> Option<MotionReport>`. It returns owned
clocks, tracks, authored keyframe snapshots and effect ramps sampled by the rendering evaluators at
`Document::time()`. It returns `None` before the first update or for a removed/non-element node. Source and
node IDs belong to that document. The rule snapshots share declaration storage and are excluded entirely
when `inspect` is disabled; no animation source history is added to shipping timelines.

`Document::capture_motion(node) -> Option<MotionCapture>` opts into the transition history independently of
the panel and event log. `capture.revision()` is a cheap change check; `capture.snapshot()` returns owned,
thread-safe records with shared before/after `CascadeReport`s and retained `TransitionSource` tracks/ramps.
Clones share one observer; separate calls create independent histories. Drop the last handle to stop capture.
Each applied update pass can establish a baseline or capture a new transition, including multiple passes in
one update. A removed target keeps its historical records but loses its baseline. Node/source IDs still
belong to the original document; snapshots do not retain that document. Ordinary unobserved elements have
no transition history, and disabling `inspect` removes the registry and capture hooks entirely.

Omit `inspect` and `reflector` to exclude the replay API and tracing fields. Features are additive: inspect the
complete application's dependency graph. CI checks shipping CLI, C and Godot graphs for both document/style
inspection and event tracing, in addition to excluding the reflector.

## Limits

This explains the base declaration cascade. Animations, transitions, runtime paint overrides and layout's used
values are separate; the report's style can differ from a live animated frame. Marker property restrictions
and other post-cascade adjustments still apply after declaration selection. Invalid parsed declarations are
diagnostics, not matched rows; variables invalid at computed-value time appear as the actual `unset` fallback.

Property links explain declaration origins. They do not expand dependencies through `var()`, relative units,
or `currentColor` on properties other than `color`, and do not certify that a custom property's token stream
can be substituted successfully. Marker restrictions and generated marker content can change the result
after that path; the panel labels this explicitly for marker selections.

Transition snapshots explain base declaration changes, not variable/relative-unit dependencies or the
runtime mutation call site that caused them. Runtime effect overrides can change a ramp without changing its
CSS declarations. Inherited motion consumers, clickable source navigation and a remote debugger remain
future work. No C report ABI is added: C, Godot, Unreal and Lumina hosts
get the shared Cascade and Motion panels through their existing optional inspector overlay.

# Sprig design

Sprig is a retained UI core with markup, immediate-mode and retained-widget front ends, styled with an HTML/CSS
subset. It runs in native apps, engine integrations and the browser. The public Rust entry point is `sprig-ui`;
engines can use the C API and their own renderer.

This document describes the local implementation as reviewed on **12 December 2026**: the 0.98.0 version line
plus subsequent local work. It is not a release announcement or evidence that the published website has been
updated. [Milestones](#milestones) separates implemented work from partial and planned work;
[Status](#status) records limitations and browser differences. Release history belongs in
[CHANGELOG.md](../CHANGELOG.md). The registries exposed by `sprig spec` and the
[compatibility inventory](../conform/compatibility/README.md) are the detailed support lists.

## Goals

- **One fast rendering core.** Compose markup, immediate widgets, Lottie, procedural shapes and engine 3D
  content without a second UI stack. Capability growth must preserve the common path's cost; optional HDR and
  emissive bloom must be pay-for-use. See [Unified content and rendering direction](#unified-content-and-rendering-direction).
- **Low update cost.** Reuse unchanged style, layout, paint and render data; keep local edits local where the
  incremental paths allow it. Zero steady-state allocations and competitive frame times are targets to verify,
  not guarantees for every page. Input, scheduling, rendering and some animations still use CPU time.
- **Consistent drawing.** Share coverage math and shapes between CPU and GPU renderers, with analytic edges,
  cached glyph/path masks and distance fields where appropriate. Image parity tests allow rounding differences;
  text, masks, filters and transforms have the limits documented below.
- **Clear authoring.** Accept familiar markup and CSS, and diagnose unknown, invalid, planned and deliberately
  unsupported input. Recognized syntax is not a promise of complete browser semantics.
- **Standards where supported.** Implement the selected CSS semantics, record differences explicitly, and test
  layout against browser fixtures. Performance constraints inform the subset; they do not excuse undocumented
  behavior changes.
- **Live editing.** Reload source while carrying matching controls' values, focus and scroll state to a new
  document. Arbitrary application state remains the host's responsibility.
- **Several front ends.** Rust callbacks, bindings, immediate mode, retained widgets and C hosts share the
  document and rendering core. There is no embedded scripting language today.
- **Separate hosts and backends.** The headless core has no windowing or GPU requirement. Optional crates provide
  the window host, wgpu, C integration and CPU reference rendering.
- **Usable without a GPU.** Native software rendering is a supported application path, not just a correctness
  reference. Ordinary controls, text/editing, scrolling and other desktop UI tasks must remain practical without
  a hardware GPU or functioning GPU API. Compare completed work with egui/ImGui-class workloads, and validate
  desktop scenarios expected of WPF/wxWidgets; preparation-only wins do not establish fallback performance.

## Non-goals

- Web compatibility. No JavaScript DOM API, no quirks, no `display: table`, no arbitrary selectors. Sprig follows
  the standards where it implements them, with browser fixtures checking layout and documented exceptions; it is not a browser.
- An editor. Agents and text editors write the source; Sprig renders it and reports what it couldn't use.

## Unified content and rendering direction

**Product goal, agreed December 2026.** Sprig should provide the UI system an application or game needs:
HTML/CSS authoring, immediate mode, retained widgets, Lottie animation, procedural vector shapes and embedded
engine content such as a 3D minimap. They must compose together without requiring a second UI framework.
This is a direction and acceptance contract, not a claim that all these capabilities are complete today.

**Performance is a design constraint, not a later optimization.** Expand capability around a fast core;
do not make ordinary UI pay for every supported feature. Make deliberate scope cuts where needed, and isolate
expensive capabilities behind explicit opt-in paths. An enabled feature may require real work; neither a 3D
scene nor bloom is promised to cost the same as a flat rectangle. If a feature cannot meet its intended budget
without burdening the common path, narrow or defer it instead of silently reducing correctness or quality.

### One core, specialized work

All front ends should share node identity, styling, layout, input/focus, inspection and retained invalidation.
Visual content converges on the same ordered rendering system: shared resource ownership, clipping, transforms,
layers, effects and composition. One pipeline means one coordinated rendering architecture, not one universal
shader, one draw call, or a ban on intermediate targets. Use specialized draws/passes where the content requires
them; retain unchanged geometry and upload only changes.

Lottie and procedural vector geometry should emit native Sprig drawing/effect records, using the same
AA and composition rules as other UI. Complete useful Lottie gaps against representative authored assets and
reference output, with explicit unsupported-feature diagnostics. Do not create a separate renderer per format.
Host-rendered 3D retains the engine's camera, materials, lighting and depth ownership; Sprig owns its placement
and composition in the UI. Direct drawing into the current target is preferred where the target, clipping and
ordering permit it. Depth attachments, rounded clipping, isolation and effects may require extra passes or
surfaces. Avoid an obligatory render-to-texture/blit for every embedded view, without removing necessary
composition boundaries. A 3D minimap does not depend on completing CSS 3D transforms.

**Speedline is optional research, not the foundation.** Sprig currently uses none of its code, including its
reader/parser. Its runtime code has not been established as production-ready by this integration. Evaluate
individual algorithms or components on correctness, representative workloads and fit; no commitment to its
renderer, scene runtime, dependency or `.pvs` format follows from its existence. The earlier M5 proposal for
Speedline scene playback is superseded by this shared-content goal. The currently recognized `scene` element
remains unimplemented; changing that diagnostic/API is separate implementation work. Reuse from Speedline or
other projects must reduce maintenance and satisfy Sprig's contracts, not introduce a parallel stack.

### Optional HDR and emissive bloom

The existing default is premultiplied sRGB rendering, with 8-bit color/target assumptions in several paths.
Keep SDR a first-class fast path. **Linear HDR composition, HDR presentation and an emissive light buffer are
planned, not implemented by this document.** Merely selecting a floating-point output texture is insufficient.

- Define an explicit working/output color contract: primaries, transfer functions, reference white, exposure,
  alpha and texture metadata. Ordinary CSS colors remain authored as sRGB. The HDR path converts inputs at
  defined boundaries and preserves linear radiance above `1.0` through its intermediate passes; alpha and
  coverage remain bounded. Audit packed colors, atlases, gradients, filters, masks, effects, host callbacks,
  readback and C/backend records. Preserve CSS filter color-space semantics through explicit conversions
  rather than silently reinterpreting all filters as linear operations.
- Add optional floating-point targets and records where needed; `RGBA16F` is a candidate, not a final ABI
  commitment. Do not widen every SDR instance or allocate HDR attachments for ordinary pages. Backends must
  negotiate format/blending/output capabilities and report unsupported requests.
- Give eligible UI, vectors, Lottie and host content an explicit emissive contribution, independently
  controllable from ordinary color/opacity. Accumulate it in a floating-point light buffer that preserves
  values above `1.0`; generate bloom from that emission and combine in linear space before output conversion.
  Specify alpha/coverage weighting, occlusion, masks, group opacity, effect ordering and bloom extent before
  implementation, so hidden or clipped content cannot leak light unintentionally. This is an emission/bloom
  buffer, not a promise that Sprig will light the engine's 3D scene.
- Let the engine own exposure, bloom and tone mapping when Sprig contributes to its HDR composition. Provide
  an explicit choice of host-owned or Sprig-owned bloom; never apply it twice. Standalone Sprig needs its own
  output conversion/tone mapping. Support HDR working content with tone-mapped SDR output as well as negotiated
  HDR display output; these are separate capabilities.
- Expose the same capabilities through Rust, C and engine backends, independent of authoring front end.
  Select public syntax/APIs only after the color/composition contract is settled. Sprig-specific emission
  controls must be documented as additions, not presented as standard CSS or standard Lottie behavior.

### Pay only for enabled capabilities

Disabled features must introduce no extra render passes, transient targets, steady-state allocations, uploads
or per-item work into an otherwise identical scene. Avoid enlarging the common records or adding universal
shader branches just to carry optional state. Put feature-specific payloads in separate records/resources and
select specialized pipelines when required. Build-time features should remove optional subsystems and their
dependencies for shipping; runtime opt-in must also leave inactive scenes on the baseline path. These are
acceptance requirements to verify, not assertions that the current implementation already meets every one.

Keep work and memory bounded when enabled: reuse targets and geometry, make effect reach/resolution and
resource budgets explicit, and report unsupported or exhausted configurations. Any quality reduction must be
an explicit host policy, not a silent fallback. Do not impose arbitrary feature-count limits as a substitute
for fixing ownership, invalidation or batching. Preserve transparent order and host/effect boundaries even
when bindless access can reduce submission overhead; see [Bindless Advantage](#bindless-advantage).

### Delivery and evidence

This sequence refines the roadmap; it does not close existing standards, controls or inspector gaps.

| Step | Deliverable | Acceptance evidence |
|---|---|---|
| 1. Baseline and contracts | Document common record/pass costs, optional feature boundaries, color/alpha ownership and backend capabilities before changing formats. | Existing SDR scenes with features compiled out and compiled in but disabled have equivalent work counters and output; CI checks CPU/GPU cost and binary-size impact. |
| 2. Mixed content | Close prioritized Lottie/vector gaps and complete shared host-content sizing/input/lifetime contracts. Add a real 3D minimap sample alongside markup, immediate widgets and animated vectors. | Representative authored assets, transformed/clipped/filtered composition, input mapping and retained-versus-fresh output; unchanged content stays retained. |
| 3. HDR composition | Add opt-in linear floating-point resources, color conversions and host integration across the core and public APIs. | Float readbacks preserve values above one, alpha/coverage and filter behavior have numeric reference tests, SDR output remains correct, and capability failures are explicit. |
| 4. Emission and bloom | Add optional emission accumulation, bounded bloom passes and host/standalone output ownership. | Test occlusion, clipping, opacity, exposure, bloom extent and host handoff; verify no double tone mapping/bloom and zero emission resources/passes when disabled. |
| 5. Integrated acceptance | Exercise the combined scene on the portable backend and Lumina, including inspector use and shipping builds without it. | Fresh/incremental parity, resource lifetime/validation checks, offscreen HDR and actual HDR presentation tests, and representative CI CPU/GPU measurements with all optional features off and on. |

Performance evidence must separate CPU update/submission, GPU duration, allocations, draw/pass counts, upload
bytes and transient/retained GPU memory. Set workload-specific regression budgets from measured baselines;
fewer bindings alone is not proof of a faster frame. Timing/profiling belongs on CI, not developer machines.
For HDR, an 8-bit screenshot cannot establish preservation of radiance: test floating-point intermediates and
final display conversion separately. Disabled-path regressions fail the feature's acceptance gate.

## Pipeline

<img alt="The viewer separates window events, document updates and render submission. Parse, style, layout and paint retain their outputs, with incremental paths and rebuild fallbacks. Ordered FrameDeltas reach a renderer-owned Mirror; the CPU render core prepares records and uploads for the GPU. The same drawing can be rendered by the CPU reference." src="pipeline.svg" width="100%">

Stages retain their outputs and use invalidation to select work. A class edit can restyle affected subtrees;
geometry changes invalidate layout; moved or restyled boxes can patch paint. Some structural edits, command
changes and complex clipping/layer cases rebuild a larger part of the pipeline. Incremental is not a guarantee
that every edit visits only the changed node.

The CPU owns the document and retained render records. The GPU has uploaded copies, atlases and targets.
Normal drawing needs no GPU readback; screenshots and parity tests do read pixels back. See
[the GPU scene](#the-gpu-scene) for the actual division of work.

### Threads

Sprig does not require a page thread. **The game thread is the thread your engine uses for game logic; the
document owner can be that same thread or a different one.** "Page thread" names the document owner in Sprig's
window host, not another thread that every embedding must start. The pipeline above shows that host's default.

A `Document` owns parsing, input routing, styles, layout and paint. It is `Send`, so a host can move it between
threads, but its updates and mutations need exclusive access. Moving ownership does not make concurrent calls
on one document safe. The renderer can work from a separate copy without borrowing the live document.

#### Choosing the owners

These are host arrangements supported by the Rust APIs, not five built-in window modes. The window host offers
the single-thread and window/page/render arrangements; an engine supplies its own scheduling for the others.
The C API's handoff restrictions are [below](#c-api-threading). GPU execution is separate from these CPU threads
in every diagram. Keep platform window/event-loop calls on the thread the platform requires.

| Arrangement | Document owner | Render submission | What it means for the game |
|---|---|---|---|
| One application thread | Game/main thread | Same thread | UI changes and drawing preparation use the game's CPU budget. |
| Game + render | Game thread | Render thread | Direct game/UI access; style and layout still run on the game thread. |
| Game/render + UI | Dedicated UI thread | Game/main thread | Moves document work off the game thread without adding a render thread. |
| Game + UI + render | Dedicated UI thread | Render thread | Both document work and render submission are separate from simulation. |
| Scheduled document task | Whichever worker exclusively owns the document for that task | Host's chosen render thread | No permanent page thread; the scheduler orders document tasks and message delivery. |

**One application thread.** Run input, game logic, UI construction, `Document::update`, render preparation and
submission sequentially. The renderer can use the document's display list and text engine directly; no mirror
or delta queue is needed. `sprig view --one-thread` / `Options::threads = false` combines the viewer's three
roles this way. That setting does **not** disable the optional text worker pool.

<img src="threading-single.svg" width="100%" alt="One CPU thread runs game logic, owns and updates the document, then prepares and submits rendering. The GPU executes separately. No cross-thread frame handoff is needed.">

**Game + render.** The game owns the document and can build immediate-mode UI or change a markup page directly.
It records deltas for the render thread. Rendering can overlap the next game update, but a large UI relayout
still delays game logic on this arrangement.

<img src="threading-game-render.svg" width="100%" alt="The game thread owns simulation and the document. Ordered FrameDeltas cross to a render thread that owns the Mirror and renderer. UI layout stays on the game thread.">

**Game/render + UI.** The game sends input and a snapshot of the UI's game data to a dedicated UI thread. That
thread owns the document and sends semantic actions back, such as a button's command or an edited value. The
game/main thread also applies frame deltas and submits drawing. This separates layout from simulation while
keeping render submission on the main thread.

<img src="threading-ui.svg" width="100%" alt="A game/main thread runs simulation and render submission. A separate UI thread owns the document. Input and game data travel to UI; UI actions and ordered frame deltas return.">

**Game + UI + render.** Give each role its own thread. Game/UI messages carry input, game data and UI actions;
document/render messages carry ordered deltas. The host chooses queue bounds and whether to wait for a particular
UI update or draw the last applied scene. Decoupling allows overlap, but queueing can add visible input latency.
Sprig does not provide a game-state synchronization protocol.

<img src="threading-game-ui-render.svg" width="100%" alt="Three CPU owners: game logic, a UI thread with the Document, and a render thread with the Mirror. Input and state go from game to UI, actions return to game, and ordered frame deltas go from UI to render.">

Several documents can share one owner thread, or independent documents can have different owners. They do not
need one OS thread per page. Keep each document's delta stream and mirror separate. A shared `FocusDomain`
coordinates focus across documents, not their updates or game data. Front ends with `Rc` state, such as retained
widgets, stay on their owner thread even though the underlying `Document` is `Send`. Immediate-mode building
runs where its document is owned; any application state captured by the builder must be usable on that thread.

#### What the page thread costs

It is not inherently a light message relay. The document owner handles hit testing, focus, typing, scrolling,
UI construction/binding, restyling, layout, text shaping and display-list paint as needed. "Paint" here builds
drawing commands; the render side prepares GPU records, glyphs and uploads, and the GPU rasterizes them. Initial
page loads, broad style changes and large text/layout changes can make document work substantial.

Unchanged frames reuse retained work, and local edits use invalidation to limit what runs. Supported animation
tracks can advance in the renderer from a clock without rerunning layout or paint; document time still matters
for input and animation events. None of this gives a fixed time budget for the page thread. Putting the document
on the game thread includes its work in that thread's frame time; a dedicated UI owner moves that work elsewhere.

#### The document/render handoff

The render side needs two things independently of the live document:

- **Glyph outlines** come from a `GlyphSource`. The `TextEngine` is one; a `Glyphs` is another, holding the fonts'
  data (shared, not copied) and the outlines it has loaded. Fonts are only ever added to an engine, so a renderer's
  `Glyphs` keeps in step by taking the ones added since it last looked.
- **Frames** cross as a `FrameDelta`: after an update, the commands it changed (a patch's ranges, or the whole list
  when it was built again), their glyphs, the canvas, clock and transitions, and the fonts the engine gained, copied
  out. The renderer's thread applies it to its `Mirror`, its own copy of the list and glyphs, then patches or
  prepares from that. Document and render work can overlap; a bounded queue or recycled delta buffers can still
  make a producer wait for the consumer. Reusing deltas preserves their buffers between frames.

Deltas are applied in order, starting with a full frame; do not drop intermediate patches to catch up. Apply
queued deltas and then draw once. `Mirror::apply` checks list/glyph/font consistency, but these are not sequence
numbers and cannot detect every skipped patch. Queue ordering and reliable delivery remain the host's job.

`sprig view` runs this way by default, as a pipeline of three threads. The window's thread only takes the
system's events and sends them on as input. The page's thread owns the document: it applies input (hit tests,
focus, typing, scrolling), watches the page's files, updates and records a delta each frame, including an empty
delta when nothing changed. The render thread applies deltas, uploads
and presents. If deltas queue up behind a slow present, it takes them all in and draws once. It hands deltas back
after presenting, so with two in flight the display's vsync paces the page and a fast page can't starve the present.
A reload resets the render thread's mirror and the renderer's glyphs (`forget_glyphs`), because the new document's
text engine numbers its fonts afresh.

#### On the web

The web playground uses the dedicated-UI-thread arrangement, with a browser worker as the UI thread. The page
calls `transferControlToOffscreen` on its canvases and hands them to a dedicated module worker
(`sprig_host.js`). The worker loads `sprig-web`, owns the `Document`, gets WebGPU from its own `navigator.gpu`
and creates the surface from the `OffscreenCanvas`; style, layout, paint, upload and submission all run there,
in the worker's own `requestAnimationFrame` loop (a timer where a browser has none). Without WebGPU, the CPU
renderer's pixels go into the other offscreen canvas's 2D context, also in the worker. The page's thread keeps
what only it can do: the DOM events, the hidden `<input>` an input method composes in, gamepad polling (workers
have no `navigator.getGamepads`), the clipboard, the cursor and scrolling the pane. It sends Sprig
`sprig_web::protocol::Message`s: the page, the pane's size and scale, input, settings, and `Edit`s from
gameplay running beside it (set text, set or toggle a class, set one inline style property, insert markup,
remove a node; nodes are named by `#id` or by the `@handle` an insert answers with). Each message is one string,
fields separated by U+001F. The worker answers input with what it did (cursor, the text field's caret box, text
to put on the clipboard, what scrolled past the page), immediately, and sends its frames' timings in batches a
few times a second, or at once when the page must act on one; the GPU's time among them is taken with timestamp
queries on the worker's own device. The keyboard leaving the canvas for the rest of the page is `Blur`, which
hides the text box over a field, and its return is `Focus`, which puts it back.

Where a browser can't hand a worker a canvas (no `OffscreenCanvas`, `transferControlToOffscreen` or module
workers), the same host script runs in the page, and `?main-thread` forces that for comparison. Both modes give
the same messages to the same `sprig_web::Session`, so only the transport differs. Answers from a worker arrive
after the browser has acted on the event, so the page predicts what Sprig takes: it cancels the keys a page acts
on (focus, caret and selection keys, Enter, Escape, Backspace, Delete, select all, undo and redo) and leaves the
browser's shortcuts alone; a drag's drop effect follows the previous answer; and copied text is written with the
async clipboard API instead of in the copy event.

The inspector runs in the same `Session` as the page (`sprig_web::inspector`): the reflector's `InspectorPanel` in
a document of its own, with user 1's input routed by the shared `InspectorInput`, so its shortcut, Escape, picking
and the panel's pointer and keys behave as in the native hosts. It draws into a second canvas the page hands Sprig
with the first (an offscreen one in a worker), laid over the pane rather than into the page's canvas: that canvas
is as tall as the page and the browser scrolls it, so a panel drawn into it would slide with every scroll until
the next frame, and the CPU path would composite a page-tall image each frame. The overlay is laid out at the
pane's size and stays put; the page sends `Scroll` with the pane's offset, which `InspectorInput::set_page_offset`
and the highlight use, and pointer positions on the page are moved to the overlay's for routing. With WebGPU the
overlay is a second surface on the same device, drawn by a sibling renderer (the page's pipelines) cleared to
transparent; on the CPU it's a CPU renderer of its own whose straight-alpha pixels the host puts in the overlay's
2D canvas. The drawing's JSON says the overlay's size, whether it changed, and code sites the panel asked to open,
which the page shows in its editor or a Rust tab, as a browser opens no editor. Reloading the markup keeps it open,
re-observes the new document and picks the element at the same place in the tree when it has the same tag. The
web build always carries the inspector: about 230 KB more compressed on a 3 MB module, against a second module
that would download the whole renderer again and could not share the page's `Document`.

#### Scheduled documents and worker jobs

A host can schedule the whole document update as a task instead of dedicating an OS thread to it. Transfer
exclusive ownership to that task, finish it before scheduling another task for the same document, and send its
delta to the renderer. Keep non-`Send` front-end state on a fixed owner thread; the document's `Send` guarantee
does not extend to every object an application attaches to its UI.

Separately, **any ownership arrangement can use a pool inside an update**. `Document::set_jobs` accepts a `Pool`
of `Jobs` (`sprig-jobs`): rayon's global pool by default with feature `threads`, an engine's own job system via
`Jobs::threads` and `Jobs::run`, or `Pool::serial()` to keep that document's work on its caller. Building Rust
without `threads` changes the default pool to serial; it does not prohibit moving documents to other threads.

<img src="threading-jobs.svg" width="100%" alt="Two independent scheduling choices: a document can move exclusively between successive host tasks, and each update may fork eligible text batches to a shared worker pool. All batch jobs join before update returns and results are applied in order.">

The pool currently splits eligible large text batches, not the whole parse/style/layout/paint pipeline into
independent stages. Each text worker shapes against shared fonts; unsupported worker cases fall back to the
owning text engine. Runs have a minimum of 2048 texts, and fewer than two runs stay on the caller. Results are
applied in order, so serial and parallel updates produce the same frame. `Jobs::run` must finish every task
before returning: the update waits for those results. A custom scheduler must allow nested work to finish if a
document task uses that same pool; use a serial inner pool if it cannot. Hosts can share a `Pool` across documents.

#### C API threading

The C build enables the default text worker pool. `sprig_document_set_jobs` selects a shared host scheduler
created with `sprig_jobs_new`, a caller-only pool from `sprig_jobs_serial`, or the default pool again with null.
Documents retain their pool and share it through reload; freeing a pool handle does not detach documents.
The host callback must join every started task before returning, including on failure. A shared pool can
receive simultaneous batches from different documents, and its final release can run on another thread.
Worker panics and batch protocol errors are reported only after the callback returns and poison the invoking
document. See [the worker-pool guide](jobs.md) and [the executable C example](../examples/c/jobs.c).
Calling the C API from one application thread keeps internal work there only when a serial pool is selected.
The C API exposes owned `SprigFrame` packets and per-stream `SprigFrameRecorder` handles.
`sprig_document_record_frame` captures the last completed update; `sprig_core_apply_frame` maintains a
render-owned mirror and prepares/patches the core without accessing the document. Captures own commands,
fonts, image pixels and effect references. A consumer can free or recycle a packet after applying it; the
core keeps its own state. Each recorder has independent font and sequence tracking. Incremental packets
must arrive in order; a gap, duplicate or stale packet is rejected before changing the core. A newer full
snapshot recovers from dropped packets or starts another renderer. First capture, skipped document updates,
scale changes and a different document automatically produce full snapshots. See [frame handoff](frames.md)
and [the native-thread C example](../examples/c/frames.c).

`sprig_core_update(core, doc)` remains the direct path and needs exclusive access to **both** handles during
the call. Use owned packets for independent document and render work, keeping the core on its render owner.
The frame queue and its backpressure belong to the host. Recycle packets only after every consumer finishes;
apply every incremental packet or request a full snapshot after dropping any. Core arrays and data pointers
remain borrowed and are invalidated by later core calls: a packet owns input to the core, not GPU uploads.
Copy upload bytes before mutating the core. Native texture keys and canvas node IDs still refer to host-owned
resources, whose lifetime must extend through actual GPU consumption. Effect callbacks may run on the render
thread under their existing thread-safe contract.

The implementation and existing checks are in [the window pipeline](../crates/sprig-host/src/pipeline.rs),
[the cross-thread document test](../crates/sprig-document/tests/threads.rs),
[the jobs contract](../crates/sprig-jobs/src/lib.rs), and [the C render boundary](../crates/sprig-capi/src/render.rs).

Spaced background tiles use the same image/gradient draw paths. Each layer carries its tile size and gaps;
CPU and GPU coverage integrate the periodic gaps without expanding tiles into draw commands. With at least
two copies on a `space` axis, the first and last touch the positioning area's edges; otherwise one copy uses
`background-position`. Patterns extend into the painting area. The gap mask uses the projected pixel footprint
under affine transforms; this is an antialiasing approximation for rotated intersections, as other shape
edges are. See [CSS Backgrounds 3](https://www.w3.org/TR/css-backgrounds-3/#background-repeat).

C render ABI 6 adds optional gap records: a spaced image/gradient's cold record is followed by one 64-byte
record whose first two floats are the gaps. Ordinary records and all buffer bindings keep their sizes. A
patch updates an existing pair in place; growing an instance from one record to two rebuilds its allocation.
Engine backends must rebuild with the generated header and shader together. The extra vertex read is only
for spaced tiles, through the same portable cold-record accessor (and Lumina device address).

Border-image spacing uses that same gap coverage, with at most nine image commands regardless of repeat
count. Unlike background spacing, its free space is shared before, between and after whole tiles, and a
region too small for one tile draws nothing. Every edge scales its own source slice by its border-image
width; only the center borrows top/left scaling with bottom/right fallback. Shared-edge coverage is enabled
only where both pieces reach the boundary. This removes the former 64-copy fallback to ordinary repetition.
See [CSS border-image drawing](https://www.w3.org/TR/css-backgrounds-3/#border-image-process).

Gradient border sources resolve once against the border-image area's size, then each slice maps the gradient
parameters into its destination rectangle. This preserves nonuniform conic/radial scaling
without rasterizing a temporary image. Linear, radial, conic and their repeating forms share the URL path's
nine-slice placement, repeat modes and optional center fill. Procedural slices retain fractional coordinates;
`border-image-width:auto` uses the corresponding border width because gradients have no natural dimensions.
Current color and image tint apply to the shared stops. Each nonempty slice adds one draw. Shape coverage
stays in common destination coordinates, avoiding seams from rounding separate coordinate transforms.

C render ABI 7 adds shared-edge flags for solid and gradient fills in `aux1.x`, above the tiling bits.
Conic gradients also use `aux0.w` for their horizontal-to-vertical stretch (1 for ordinary conics).
Buffer sizes and bindings are unchanged. The Rust `Cmd::Fill` now carries `joins`, in top/right/bottom/left
order; ordinary fills use `[false; 4]`. CPU and GPU use the same half-open edge partition as URL image slices.
ABI 8 adds a primary source argument to `sprig_layer(p, source)` for optional bindless composites. It changes
neither GPU records nor paint math. Backends must rebuild the current header, shared shader and binding wrappers
together; uniform wrappers ignore the new argument. Lumina retains its device-address accessors.
ABI 9 adds a border-color flag and side selector to existing track-header bits. Records keep their sizes,
but engines must rebuild against the matching header and shared shader to evaluate independent color tracks.
ABI 10 uses reserved radius-binding words for independent corner-track references. Follow each binding's next
index; not every reserved binding slot is reachable. Rebuild the library, header and shader together.

Fill gradients (linear, radial and conic backgrounds, repeating or not, tiled or not) bake their colors once,
when built, into a ramp that follows their stops in the stops buffer ([strip.rs](../crates/sprig-render/src/strip.rs)).
The ramp starts with a three-record header. For five stops or more, a strip of evenly spaced points over the
stops' range follows: 16 bits per premultiplied channel, 16 intervals for each stretch between stops (at most
1024). A fragment computes `t` as before, then reads the two points around it and mixes them, where the stop loop
read every stop up to `t`. Fewer stops keep the loop, which is cheaper than reading a strip; on an Intel Arc,
eight-stop and six-stop gradients drew about 15% faster from a strip, while two- to four-stop gradients drew no
faster. Points are mixed from the same premultiplied 8-bit stop colors the loop mixes, so a strip color matches
the loop's to within a 256th of an 8-bit step. An interval holding a stop where the colors bend or jump (a hard
stop, an end stop, or offsets the GPU could place on either side) is marked, and the loop colors it, so hard
stops and repeating boundaries stay exact. The header also says where every stop the loop would mix is
transparent, before one offset and past another, so those fragments are colored without reading any stop. A
gradient with such a clear end has a header even without a strip. The fragment shader tests the clear ends first,
before shape coverage, tiles and clips: a pixel there draws nothing, exactly as the full path would color it.
Small tiled gradients that are mostly transparent, such as a star field of dots in `background-size` tiles, then
cost about what a solid fill does per pixel; on an Intel Arc, a HUD's three full-width star layers drew in less
than half the time. Rendering each tile once into an atlas would still shade every covered pixel, and keeping that
atlas updated when stops animate would cost more than this test. Spaced tiles and repeating linear gradients,
which filter across the pixel, skip the test. The vertex stage reads the clear ends too
(`gradient_reach`): a linear or radial gradient that fades out before its box's edges, such as a page's soft
glow, draws only the box around the band or ellipse it colors, a unit wider, so its clear pixels aren't shaded at
all; on an Intel Arc, the achievements example, under two such glows, went from 4.50 to 4.23 times
`sprig capture --gpu-time`'s fixed reference. Frame stats count the cut quad. Recoloring a gradient, or moving its stops,
bakes the ramp again and writes it over the old one in place when it fits (the stop count is the same), so a
patch uploads only those records; animated stops restyle and patch this way every frame. Path gradients
(glyphs and SVG brushes), spaced tiles' nine samples and repeating linear gradients' pixel-wide filter keep the
loop. The CPU renderer always walks the stops, and the parity tests compare against it. ABI 12 adds
`SPRIG_GRADIENT_RAMP` to a gradient's `aux1[0]` flags: the ramp follows its stops. Records keep their sizes and
bindings; rebuild the header and shared shader together.

## Bindless Advantage

Review of the in-tree Lumina backend and the local Lumina Vulkan RHI, December 2026. These are implementation
findings and proposed improvements; no GPU speedup has been measured. The portable render core stays independent
of Vulkan, Slang and descriptor-set layouts.

**Already in place.** [SprigPaint.slang](../examples/lumina/Source/SprigPaint.slang) reads instances, colors,
clips, cold records, gradient stops, transforms and pass globals through device addresses. An 80-byte root block
holds eight addresses and four texture heap indices; Lumina passes its address through push constants. Effects
have a separate 16-byte root. The engine supplies texture slots for opaque image keys without copying those images
into Sprig's atlas. The shared coverage and animation math comes from the generated HLSL, so the Vulkan host does
not maintain a second paint implementation. The shader accesses textures through the engine's descriptor heap;
buffer addresses do not remove image descriptors. See the Vulkan guidance on
[buffer device addresses](https://docs.vulkan.org/guide/latest/buffer_device_address.html) and
[descriptor indexing](https://docs.vulkan.org/samples/latest/samples/extensions/descriptor_indexing/README.html).

**Immutable roots (implemented).** The adapter now reuses paint/effect roots whose complete buffer-address
and texture-slot tuple repeats within one `Draw` invocation. Its open-addressed table retains CPU storage but
invalidates GPU addresses at each invocation. Uploaded roots stay immutable; Lumina's frame-slot fence controls
their transient allocation lifetime. Counters distinguish requests, copies, reuse and payload bytes. Standalone
tests exercise key completeness, collisions, growth, reset and failed uploads; the engine self-test compares
cached and uncached rendering byte for byte. This reduces duplicate root uploads without changing draw order.
The self-test reports sample-specific counters, not GPU timing or a general performance guarantee.

**Mixed images and composites (implemented).** `Pass::image_batches` and the C API's `sprig_core_pass_items_batched`
merge adjacent image/instance runs only when their global instance indices are contiguous. The portable records
and ordinary pass stream are unchanged. `sprig_core_image_sources` supplies opaque keys and instance indices;
Lumina resolves them into a backend-owned array of heap slots, defaulting other entries to the image atlas.
The vertex wrapper passes the selector in the reserved flat `tail.z` varying; the shared `sprig_image(p, source)`
accessor samples it with `NonUniformResourceIndex`. Distance-field glyphs still select the atlas.

`Pass::texture_batches` and `sprig_core_pass_items_bindless` also merge unmasked layer composites into
adjacent contiguous runs. `sprig_core_texture_sources` gives each external image's opaque key or composite's
source pass. Lumina resolves the source pass to its target heap slot, including late backdrop passes. The
same flat selector reaches `sprig_layer(p, source)` for LAYER, BLUR and HOST instances; MASKED keeps its per-draw
layer and separate mask texture. No second selector buffer, larger instance record or extra pass is needed.
The ordinary and image-only interfaces remain available. Target offsets and shared coverage math are unchanged.

Lumina enables this only when its RHI reports **enabled** sampled-image non-uniform indexing. The fallback
shader omits that capability entirely and uses the original per-draw image/layer slots. The uniform path does
not enumerate or resolve selectors. The sample includes the small RHI capability patch it requires.
Selector allocations are now persistent and immutable: a complete comparison
of resolved heap slots and table length reuses the address across invocations and frame slots. Changes allocate
a replacement and defer retirement of the old generation through Lumina's submitted and open command lists.
Instance edits, atlas/target replacement and host slot rebinding are included in the comparison; CPU core-pointer
identity is not used as a cache key. Removing all external images and composites, or shutting down,
retires the allocation.
CPU resolution/comparison still runs per invocation. Changed tables upload four bytes per global instance;
unchanged tables upload zero. Sparse patching is not implemented. No GPU speedup is claimed.

Host callbacks, effects, masks, backdrop copies and pass boundaries remain batching boundaries. Pass-item
getters share scratch storage, so the sample owns its outer pass list before a backdrop reads another list.
Tests cover source replacement,
external-to-atlas conversion, fresh-core equivalence and item order. Shader checks compile both variants and
inspect SPIR-V capabilities/decorations; the native self-test compares mixed engine/atlas images against both
the unbatched renderer and the CPU reference. With composites included, at both tested times (1.0 and 1.7
seconds) the native sample reduced 37 draws to 26 with byte-identical batched/unbatched pixels. Its complete
pass stream has 28 items versus 33 with image-only batching. Cached roots copied 1,328 payload bytes versus
1,888 with reuse disabled. These are fixture-specific functional counters, not timing results.
The same fixture uploads zero selector bytes on an unchanged invocation and 2,540
on host slot rebinding or forced replacement. The new self-test also rebinds slots between draws in one
command list: both generations match independent unbatched output, and earlier draws keep their original
image selection. CPU/GPU comparisons and the inspector overlay pass at both animation times.

**The remaining costs are visible in the adapter.** Without batching, external images resolve an opaque key
through `TextureSources` and replace the draw's `Images` slot. Composites with gaps in global instance order
and masked composites still draw separately. The shader fetches a cold record and follows clip and transform
indices when the item needs them.
These are offsets in directly addressed arrays, not descriptor lookups. Removing every index would enlarge
records, complicate relocation and invalidate more bytes when a buffer grows; pointers alone do not establish
that the resulting shader is faster.

| Work | Expected advantage | Contract and validation |
|---|---|---|
| Immutable draw roots (implemented) | Repeated complete tuples share one transient copy; the CPU table retains storage | Invocation-scoped invalidation, immutable payloads and frame-slot retirement; functional counters and cached/uncached image checks. |
| Per-instance image references (implemented) | Adjacent external and atlas images share a draw | Backend-owned selector array, contiguous instance ranges, unchanged ordering and explicit host/effect/mask/backdrop/pass boundaries. |
| Non-uniform image/layer access (implemented) | Enables mixed-image/composite draws on capable devices | Enabled feature check, separately compiled fallback, SPIR-V capability/decoration checks and mixed-image output comparisons. |
| Retained primary texture selectors (implemented locally) | Unchanged resolved tables need no selector upload | Immutable persistent allocations, complete table comparison, deferred retirement; tests include slot rebinding between draws on one command list and forced fresh-copy references. |
| Per-instance unmasked composites (implemented locally) | Contiguous images, paint and unmasked composites share draws across source targets | One primary selector per global instance, including late passes; masks retain per-draw bindings. C tests check source uniqueness, ordering, resize and fresh-core equivalence; native comparisons cover fallback and in-flight generations. |
| Ordered indirect draw packets | Reduces CPU submission work for compatible runs | Lumina has indirect drawing, but a batch also needs per-draw root selection (for example a draw-ID table). Do not assume its current single-root `CmdDraw` interface already does that. Never reorder transparent UI or move draws across host/backdrop/effect boundaries. |
| Inspect accessor lowering and specialize only proven hot paths | May reduce loads, branches and register pressure in the shared paint shader | Compare SPIR-V and CI GPU captures first. Keep the common math and portable accessors; specialize bindings or a small number of item families instead of hand-porting the full shader. |
| Retained upload and resource lifetime contract | Makes engine frame overlap safe without whole-scene uploads | Upload changed ranges, then establish transfer-to-read dependencies. Keep old allocations, texture slots and borrowed external images alive until all queued consumers finish. A valid CPU handle is not evidence that an old GPU address remains live. |

Next are cloud comparisons of composite batching and sparse selector updates where worthwhile. Compare
atlas-heavy text, many independent engine images, deep clips, animated radii and filter/backdrop scenes.
CI should report draw count, root bytes, changed upload bytes, CPU submission
time and GPU duration separately; fewer bindings is not evidence of cheaper fragments. Preserve the CPU/GPU
image comparisons, FXC/DXC coverage and Vulkan validation. Batching must not weaken host callbacks, custom effects,
AA controls, texture ownership or frame handoff. This work complements G21's remaining engine adapters.

## Inspector and standards completion

The development host's optional `inspector` feature exposes the existing reflector with **Ctrl+Shift+W**.
The CLI enables it by default; `cargo build -p sprig-cli --no-default-features` omits it. Applications opt in with
`sprig-ui` features `window,inspector`; omitting `inspector` removes the host overlay and its shortcut, and omitting
`reflector` as well leaves out that library. Features are additive across a Cargo dependency graph, so a shipping
workspace must not enable them through another dependency.

The overlay owns a separate document and renderer. It shows the element tree, attributes, selected computed
properties, original markup locations, diagnostics and a selected box. It opens picking; while picking, the element under the pointer is selected live (the page gets a pointer leave,
not the hover), a click keeps it and Escape stops picking before a second Escape closes. The outline is a tree: rows close and open, a pick
opens the rows it's in, the arrow keys walk it, and a filter keeps the rows whose element or code line matches.
Widgets only keeps the rows with code sites of their own, nested by those alone, and picks select the widget. Painted picks use `Document::painted_at`, which counts `pointer-events: none` boxes. Focus picks the page's focused element each time focus moves.
It docks down the right edge or floats as a window (dragged off by its title bar, moved by it, sized by its
corner, kept within reach on screen), and its Close button asks the host to close it as the shortcut does.
Code sites: the tree keeps, per node, where the app's code built it (a file, line, column and, from C, a
function), interned once per place and nothing on pages that never set one. Rust's widgets and `ui!` record
`#[track_caller]` locations (parts a widget builds in closures take the widget's); C passes `SPRIG_HERE`, and
widgets it doesn't place record none. The panel shows a widget's own site, a part's widget's, and the chain of
containers around it. Clicking a site, or a markup file's location, asks the host to open it; Sprig's window runs
`SPRIG_EDITOR` (VS Code by default), and other hosts take the request. A site set on an element already shown
appears when the page next changes.
The source view shows a file/fragment name, line, character column and bounded original start tag. Parsed nodes
keep their source through insertion, cloning, moves and templates; runtime-created nodes have no markup source.
This is authorship information, not an assertion that runtime attributes still match the original text.
Per-attribute runtime provenance remains missing; inline diagnostics after edits can still use authored offsets. Fragment
sources are retained for the document lifetime, like stylesheet sources; reuse templates for repeated instances.
Escape closes the inspector before it can close the app. Both one-thread and page/render hosts use ordered, recycled deltas for it. Closing
releases its document and GPU renderer. No overlay document or GPU scene is constructed while it is closed. Inspection currently
shows box bounds, not exact transformed outlines, GPU captures or a remote debugger.
The collapsed Cascade section now explains the base cascade on demand using the rendering cascader itself.
It records expanded longhands, resolved variables, selected/overridden declarations and rollback selection,
with origin, importance, matching specificity, layer names and original stylesheet spans. Inline styles and
presentation hints are labeled as current values rather than pointing into stale markup. Ancestors and UA
defaults are optional views; Refresh works even without page rendering damage. Generated boxes resolve through
their authored owners, including nested markers. The `inspect` feature exposes `Document::inspect_cascade`
without widgets and is omitted from shipping feature graphs. Reports replay ancestry, not layout or painting;
per-property inheritance paths now link to their supplying ancestor or reset, including pseudo-elements,
custom properties, invalid-variable fallback and CSS-wide defaulting. These paths explain declaration
origins, not variable/relative-unit dependencies or post-cascade marker adjustments.
The separate lazy Motion view shows retained animation clocks, pause/delay/fill state, resolved property
tracks and samples, actual interrupted transition endpoints and custom-effect parameter ramps. It refreshes
on clock-only frames. Keyframe source snapshots identify the rule applied to the running timeline even while
a replacement stylesheet is pending. `Document::inspect_motion` exposes the same owned data without widgets;
the source metadata and API are excluded when `inspect` is disabled. While Motion is open, an independent
`Document::capture_motion` observer retains up to 32 new transition records with applied before/after base
cascades, source locations, timing declarations and interrupted endpoints. The first observed update
establishes a baseline; existing transitions are not backfilled. Closing or changing selection drops the
observer. Clock-only updates share the baseline; observed restyles replay ancestry. The bound is on record
count, not source bytes. Shipping builds omit the capture registry and hooks. Variable/unit dependencies,
inherited motion consumers and runtime mutation call sites remain open.
See [inspector contracts and limits](inspector.md).
Event inspection now uses independent bounded observers in `sprig-document`'s optional `event-trace` feature,
enabled by `sprig-reflector` and also exposed as `sprig-ui/event-trace` for hosts with their own debugger.
The panel retains 128 input outcomes and animation/transition notifications, with frame,
document-clock time, user and the target's selector at capture time. Text, animation/property names and selector labels
are limited to 256 characters each; shortened entries and discarded older records are identified. Pause freezes
capture without replay on resume, Clear affects only this observer, and the selected-element filter limits the
view. Clicking a live event target selects it; removed targets keep their old label without selecting reused IDs.
Input history survives updates even when page damage is `NONE`. Capture neither enables nor drains the
application log; closing drops the observer and reload starts a new history. Multiple observers are independent,
and snapshots can be read on another thread without moving page ownership. Shipping graphs without the
reflector omit the tracing feature and its state. This records input outcomes and animation notifications, not
raw platform input, script mutations, handler call stacks or event bubbling. Those remain debugger extensions.

The C API now has an optional `inspector` Cargo feature. Hosts opt a document in with
`sprig_document_enable_inspector`; user 1's Ctrl+Shift+W, Escape, picking and panel input are then routed by the
library. Other users retain their input and focus. The owner updates an independent overlay even when its own
damage is `NONE`. `sprig_document_inspector` borrows that overlay for a separate core/backend; fetching it again
per frame avoids retaining a handle across closing or reopening. Overlay outcomes never masquerade as nodes
of the inspected document. The Rust and C adapters share `InspectorPanel` in `sprig-reflector`.

Lumina now enables this in its development sample and renders the overlay with a separate instance of the same
backend. It allocates nothing for the overlay while closed, retires its GPU resources on close, and its self-test
opens, closes and reopens through the shortcut before checking the overlay against the CPU renderer. Set
`SPRIG_INSPECTOR=0` when building the sample, and omit the C library's `inspector` feature, to exclude both the
sample adapter and reflector widgets. Capability stubs remain in the C ABI. CI checks the shipping dependency
graph as well as the enabled tests. Godot also exposes Ctrl+Shift+W through its optional `inspector` feature,
enabled by default in the sample. Its overlay uses a separate RenderingDevice surface or CPU texture, follows
the view's zoom, and releases resources on close. Build that extension with `--no-default-features` to omit it.
Sprig's window, `sprig record`, Godot, Unreal and the C adapter share gesture ownership, shortcut handling and
picking in `sprig-reflector::InspectorInput` (a host that scrolls the page itself says how far with
`set_page_offset`); the Godot runtime test checks both rendering paths and input conversion.
Unreal draws the overlay through a separate render-target slot above the page in Slate, at the view's DPI scale.
Ctrl+Shift+W works while the view has keyboard focus; Escape closes it, and closing or loading a new page
retires the overlay's resources. The Unreal self-test exercises the native input bridge, picking, resizing,
closing/reopening and GPU/CPU comparisons. Its Shipping target excludes both the Rust feature and the native
overlay code, using a separate Rust library directory so skipped Cargo builds cannot link the development copy.

### Standards policy and remaining audit

CSS is maintained as modules at different levels; “CSS3” is not a single completion checklist. Use the
[CSS snapshot](https://drafts.csswg.org/css-snapshot/) as the module inventory, then record supported syntax,
semantics, diagnostics and tests per module. Prefer standard names when their semantics fit. Do not strip prefixes
blindly: the [Compatibility Standard](https://compat.spec.whatwg.org/#text-fill-and-stroking) specifies the
`-webkit-text-fill-color` and `-webkit-text-stroke*` names themselves. Text fill is implemented, including
inheritance, currentColor, CSS-wide resets, transitions and keyframes. Text strokes are implemented too,
with animated color, discrete width animation and computed-width inheritance;
no unprefixed aliases are invented. Other unsupported prefixed properties do not advise using an unprefixed
name which may not exist.

`nav-up/right/down/left` are in the [CSS UI 4 working draft](https://drafts.csswg.org/css-ui-4/#nav-dir), rather
than an established browser-wide routing API. They now route arrows/d-pad input to the first matching ID in
tree order, including ordinary elements without `tabindex`. Self-targets hold focus without scrolling; missing,
disabled or hidden targets fall back to geometric navigation. Focus remains per-user, survives live reload,
and leaves a target when it is removed, disabled or hidden. Text editing, control keys and `navkeys="app"` keep
precedence. Each document is its own root context: `current`, `root` and nonexistent named frames resolve
locally. A FocusDomain is not a target registry; cross-document routing still needs a host contract.
See [input](input.md#directional-focus-routes-draft-css-ui) for syntax and limits. Routes support discrete
animation, including escaped ID selectors. Cross-document routing remains the host's responsibility.

Remaining standards work is tracked once in [Milestones](#milestones): animation breadth,
text/navigation gaps, conditional rules and writing modes. Fixes to existing support take
priority over advertising new syntax. This source review is not a complete semantic audit of every CSS module;
[Status](#status) and the compatibility report keep known differences visible.

## Where each piece comes from

| Piece | Source | How |
|---|---|---|
| Node tree, events, invalidation | slate-rs (ideas) | Re-implemented as a generational arena with dirty bits; slate-rs's `Reply` deferred effects and snapshot-then-route event handling carry over. Its `Rc<RefCell>` tree and compile-time `ui!` macro don't. |
| Layout | [taffy](https://github.com/DioxusLabs/taffy) 0.16 (code) | Copied whole into `sprig-flow` (MIT, its notice kept): CSS block, flexbox and grid, tested against browsers, with its own layout cache. Sprig's own from there, cut to what Sprig lays out with, its lengths plain integers rather than tagged pointers, so it can be changed to pool its scratch and fit how Sprig caches. |
| Threads | [rayon](https://github.com/rayon-rs/rayon) (dependency, feature `threads`) | The default `Jobs`: a batch's runs on rayon's global pool. Everything else about splitting work (how big a run is, which worker it gets, applying results in order) is Sprig's, so a host's own job system runs the same batches. |
| Shaping and glyphs | Glyphux | HarfRust shaping, bidi and line breaking through `glyphux-gpu`; MSDF glyphs from its atlas on the GPU. Sprig adds what UI text needs on top: caret, selection, ellipsis, a shaping cache, atlas pinning, and a small-size path for crisp body text. Fonts are the built-in Inter and what the host adds; with system fonts on, also the installed fonts, found by a scan of the platform's font directories that reads only each file's name, OS/2 and fvar tables, once per process, and loaded when a page first names them. A paragraph with a glyph its fonts lack is laid again with the platform's fallback fonts. |
| Analytic antialiasing | Sprig's own | Trapezoid-CDF pixel coverage, a Jacobian clamp and rounded-rect, border and dash evaluators in a UI-specific paint layer with compact instances, y-down coordinates, retained per-node instance ranges and a clip stack that intersects. |
| CPU reference renderer | Sprig's own | A CPU rasterizer for the display list; GPU output is image-compared against it, and agents get deterministic PNGs from it. |
| Animated vector content | Sprig's Lottie implementation and vector/effect primitives; external code evaluated individually | Lottie emits native drawing commands. The earlier Speedline integration proposal is superseded by [Unified content and rendering direction](#unified-content-and-rendering-direction); Speedline is not a dependency, and `scene` remains unimplemented. |

## The subset

The tables below summarize support; they are not an exhaustive CSS inventory. `sprig spec` prints the current
property and element registries, accepted values and diagnostics. The compatibility report also lists missing
standard features, Sprig additions and differences. Keep these sources together when support changes.

### Markup

The parser accepts HTML-shaped elements, attributes, text and comments. Prefer explicit closing tags and
quoted attributes. It reports malformed input, but also performs limited recovery, including optional end tags;
it is neither a strict XML parser nor the full browser HTML parser. The
[element registry](../crates/sprig-dom/src/markup.rs) is the complete list.

| Elements | Current behavior |
|---|---|
| `html`, `head`, `body`, `title`, `meta`, `link`, `style` | Document structure, metadata and stylesheets |
| `div`, `section`, `header`, `footer`, `nav`, `main`, `aside`, `article`, `form`, `address`, `blockquote`, `figure`, `figcaption`, `dl`, `dt`, `dd`, `ul`, `ol`, `li` | Block containers with user-agent defaults; native list markers are under validation below; browser form submission is not implemented |
| `p`, `h1`–`h6`, `pre` | Text blocks; `pre` preserves whitespace and ignores its initial newline |
| `q` | Inline quotation, with language-aware generated marks and optional `cite` metadata |
| `span`, `a`, `b`, `strong`, `i`, `em`, `small`, `sub`, `sup`, `code`, `kbd`, `samp`, `var`, `cite`, `dfn`, `mark`, `s`, `del`, `u`, `ins`, `abbr`, `time`, `label` | Inline elements, with typography/control behavior where supplied by the user-agent sheet and input system |
| `br`, `hr`, `button` | Line break, thematic rule, focusable button |
| `input`, `textarea` | Text/password editing, checkbox, radio and range; multiline editing through `textarea`. Specialized browser validation/input types are not complete. |
| `select`, `option`, `optgroup` | Drop-down and single/multiple list selection |
| `img`, `canvas`, `lottie` | Images, host drawing and the implemented Lottie subset; canvas/Lottie children are fallback and not rendered |
| `svg`, `g`, `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`, `defs`, `linearGradient`, `radialGradient`, `stop`, `clipPath`, `mask`, `symbol`, `use`, `text`, `tspan` | SVG subset described under Vector drawing, Masks and SVG text |
| `scene`, `script` | Recognized as planned, with diagnostics; no Speedline scene playback or embedded script execution |

Attributes cover identity/classes, inline styles, media addresses, control values and selection, focus, drag/drop
and SVG geometry/presentation. `data-*` supports selectors, bindings and host data. `navkeys="app"` gives a widget
its own directional keys and committed text after native controls; `navkeys="dpad"` leaves controls Left and
Right (a checkbox turns off and on) and moves the focus on Up and Down, for menus driven by a pad. See [input.md](input.md) for routing and [engines.md](engines.md) for host drawing and
textures. An `on<event>` name does not install an embedded script runtime; the host implements behavior.
SVG presentation attributes enter the author cascade below author stylesheet rules. Unknown or unsupported
features should be reported; known implementation differences remain listed under [Status](#status).

### Selectors

Type, `.class`, `#id`, `*`, `[attr]` and `[attr=value]`, compound selectors (`button.primary`), descendant (`a b`) and
child (`a > b`), next-sibling (`a + b`) and subsequent-sibling (`a ~ b`) combinators, selector lists, and the pseudo-classes `:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, their per-user forms `:hover-by(n)`, `:active-by(n)`, `:focus-by(n)`, `:focus-visible-by(n)` and `:focus-within-by(n)`, `:disabled`, `:enabled`, `:checked`, `:open`, `:placeholder-shown`, `:root`,
`:first-child`, `:last-child`, `:only-child`, `:nth-child(an+b)`, `:nth-last-child()`, `:nth-of-type()`,
`:nth-last-of-type()`, `:first-of-type`, `:last-of-type` and `:only-of-type` (`odd`, `even`, `3`, `2n+1`, `-n+3`), and for drag and drop `:dragging`, `:drop` (`:drop(valid)`) and `:drop(active)`. Sibling combinators follow
[Selectors](https://www.w3.org/TR/selectors-4/#adjacent-sibling-combinators): they compare element siblings
under the same parent, skipping text/comments; hidden elements still count. Mixed child/descendant/sibling
chains backtrack correctly, including subjects with `::before`/`::after`. `@supports selector()` recognizes them.

The rule index separates descendant dependencies from preceding/following-sibling dependencies for class, ID,
attribute and interaction-state changes, including tests nested in logical pseudo-classes and position filters. A run of `+` visits only its
maximum following-element distance; `~` visits following siblings. Descendants are rematched only when the
selector path requires it (ordinary inheritance still propagates). Insertions, removals and moves rematch the
affected sibling lists, or their subtrees when necessary, only while active rules depend on those relationships.
General-sibling matching caches prefix results for each selector suffix and element during one cascade over an
immutable tree and sheet set. This avoids repeating a full scan of earlier siblings for every row. Cache state
never survives a mutation/pass. Functional tests check visit counts, mutation scope, fresh-frame equality and
worker parity; no timing improvement is claimed. Low-level cascade users must consult both
`RuleIndex::affects_descendants` and `affects_siblings` when queuing mutation restyles; `SiblingRestyle` carries
both `preceding` and `following` element distances and whether their subtrees need restyling. Column
combinators (`||`) remain unsupported.

`:nth-child(an+b of S)` and `:nth-last-child(an+b of S)` count only element siblings matching the complex-selector
list `S`, including the subject. `of S` is not part of `:nth-of-type()` or `:nth-last-of-type()`. Hidden elements
still count unless excluded, as in `:nth-child(even of :not([hidden]))`. The filter is strict: one invalid argument
invalidates the rule; nested `:is()` and `:where()` keep their forgiving behavior. Specificity is one pseudo-class
plus the most specific filter argument. Logical functions and position filters share a 32-level nesting limit.
Each filter builds ranks once per parent within an immutable cascade pass, including nested filters; the public
standalone matcher does not retain selector-identity caches. Membership changes rematch the affected direction,
composing inner and outer relationships when both directions or descendant subtrees are involved.
See [Selectors 4 structural positions](https://www.w3.org/TR/selectors-4/#the-nth-child-pseudo) and
[the filtered rows example](../examples/filtered-rows.html).

[`:has()`](https://www.w3.org/TR/selectors-4/#relational) takes a list of relative selectors, each starting with
a descendant relation, `>`, `+` or `~`: `.card:has(> img)`, `li:has(+ li.active)`. It's strict, like `:not()`;
its specificity is its most specific argument's; it can't hold another `:has()` or a pseudo-element. Each argument
is stored as a complex selector ending in the element it's written on, the anchor, and is matched from the elements
it can find: the anchor's children, its descendants, its next sibling or its following siblings (and theirs, when
the argument goes down from there). The rule index keeps the features arguments test and the compounds `:has()`
is written on, with what their selectors style from them. A class, ID, attribute or state change on an element
restyles the ancestors that could be anchors (and their siblings, for arguments starting with `+` or `~`), and an
added, moved or removed element does the same from its parent up. An argument whose `:is()` or `:lang()` can read
above the anchor also restyles the changed element's subtree.

Attribute tests support `=`, `~=`, `|=`, `^=`, `$=` and `*=`. The [Selectors case flags](https://www.w3.org/TR/selectors-4/#attribute-case)
`i` and `s` force ASCII-insensitive and exact value matching, respectively. Without a flag,
[HTML's attribute list](https://html.spec.whatwg.org/multipage/semantics-other.html#case-sensitivity-of-selectors)
sets insensitive defaults on HTML elements, including `dir`, `lang` and `type`; SVG defaults remain sensitive.
Stored values keep their original text. Element HTML/SVG identity survives moves and clones, and participates
in `*-of-type` counting. Fragment insertion and element creation use their parent's context. This is still an
HTML-shaped parser: element/attribute names are lowercased; XML namespaces, namespace selector syntax,
MathML and complete browser foreign-content parsing are not implemented.

`:not()`, `:is()` and `:where()` accept lists of complex selectors, with nesting up to 32 levels. `:not()`
and `:is()` take the specificity of their most specific argument, whether it matched or not; `:where()` adds
none. `:is()` and `:where()` discard invalid arguments while keeping valid ones, with a diagnostic for each
discarded argument; an invalid argument invalidates the whole `:not()` rule. Arguments support descendant,
child, adjacent and general sibling combinators, but cannot contain pseudo-elements. These functions can appear in any compound, including before `::before` or
`::after`. Changes to nested class, ID, attribute, interaction and structural tests invalidate the same elements
as ordinary selector tests. The dependency compiler composes inner relationship paths with the outer selector
without expanding combinations of alternatives. Positive alternatives index their rightmost subject's
class/ID/type; ancestor or sibling keys are never mistaken for subject keys. Negation uses no such shortcut
unless another part of the compound provides one. Prefix caches distinguish nested arguments within the
immutable cascade pass, so one failed alternative cannot hide a different successful one.
This follows [Selectors 4 logical combinations](https://www.w3.org/TR/selectors-4/#logical-combination).
See [the selector example](../examples/logical-selectors.html).

`:lang()` tests the nearest inherited `lang` attribute. It accepts identifiers or strings, lists and quoted or
escaped wildcard ranges, following [Selectors 4](https://www.w3.org/TR/selectors-4/#the-lang-pseudo) and
[RFC 4647 extended filtering](https://www.rfc-editor.org/rfc/rfc4647.html#section-3.3.2). An explicit empty attribute
stops inheritance: `:lang("")` matches unknown language, while `:lang("*")` matches tagged content, including `und`.
A function adds one pseudo-class of specificity regardless of its list length. Language changes invalidate
inheriting descendants and the sibling/filtered-position relationships that depend on them. Language owners and
normalized tags are cached within each immutable cascade pass, with iterative ancestor walks.

Ranges and tags use RFC 5646 canonical aliases, extension ordering and extlang form from a pinned IANA registry;
for example `iw` and `he`, or `cmn` and `zh-cmn`, compare consistently. Private-use and extension payloads stay
opaque. No locale negotiation, HTTP/meta default-language inference or XML attribute-namespace interpretation is
provided; set `lang` on the page/container and on translated overrides. `lang` does not set writing direction,
change the translator's locale, or enable locale-specific casing/shaping. See [localization](localization.md).
Chrome 158.0.8127.108's captured queries use older identifier/prefix behavior: quoted/list/wildcard ranges,
canonical aliases and implicit intermediate-subtag matching differ. Tests distinguish that browser subset from
the Level 4/RFC expectations. [The language example](../examples/language-styles.html) shows inherited styling.

### Compatibility reporting

The [online CSS inventory](https://azazel-labs.github.io/Sprig/conform/#compatibility) joins
Sprig's property registry to a pinned W3C Webref inventory, so missing properties remain visible.
It also lists selectors, at-rules, functions, descriptors and value grammars, with separate additions
and behavior differences. See [the inventory maintenance guide](../conform/compatibility/README.md).
Its layout fixture percentage is not a percentage of CSS implemented. A recognized property still
has only the accepted value subset shown by `sprig spec`.

### Properties

| Group | Properties |
|---|---|
| Box | `display` (`block`, `flow-root`, `inline`, `inline-block`, `flex`, `inline-flex`, `grid`, `inline-grid`, `none`), `position` (`static`, `relative`, `absolute`, `fixed`), `z-index`, `inset`, `top`/`right`/`bottom`/`left`, `width` and `height` (lengths, `auto`, `min-content`, `max-content`, `fit-content`, `stretch`), `min-*`, `max-*`, `aspect-ratio`, `box-sizing`, `overflow` (`visible`, `hidden`, `scroll`, `auto`), `scrollbar-width` (`auto`, `thin`, `none`), `scrollbar-color`, `float` (`left`, `right`), `clear` (`left`, `right`, `both`), `contain` (`layout`, `paint`, `style`, `size`, `inline-size`, `content`, `strict`; style containment scopes quotation depth and counter mutations; size containment sizes the box as if empty in its axes, with the inline axis horizontal) |
| Spacing | `margin`, `padding`, and their sides; `gap`, `row-gap`, `column-gap`; logical properties: `margin-block`/`-inline` and `padding-block`/`-inline` with their `-start`/`-end` sides, `inset-block`/`-inline` and sides, `border-block`/`-inline` with sides and `-width`/`-style`/`-color`, `border-start-start-radius` and the other three corners, `inline-size`, `block-size` and their `min-`/`max-` forms (horizontal writing mode: block sides are top and bottom, inline sides left and right, swapped by `direction: rtl`) |
| Flex | `flex`, `flex-direction`, `flex-wrap` (with `balance`, which shares items out so the longest line is as short as it can be), `flex-line-count`, `flex-flow`, `flex-grow`, `flex-shrink`, `flex-basis` (with `content`), `order` (also for grid auto-placement), `justify-content`, `align-items`, `align-self` (`self-start` and `self-end` follow the item's own `direction`), `align-content`, each with `safe` or `unsafe` before a positional keyword |
| Grid | `grid-template-columns`, `grid-template-rows` (with `[line names]`), `grid-template-areas`, `grid-template`, `grid-auto-columns`, `grid-auto-rows`, `grid-area`, `grid-column`, `grid-row` (by number, name or span), `grid-auto-flow` |
| Paint | `background` / `background-image` (any number of layers) / `background-color`, `background-size` (lengths, `auto`, `cover`, `contain`), `background-position` (one to four values, including edge offsets), `background-repeat` (`repeat`, `no-repeat`, `round`, `space`, `repeat-x`, `repeat-y`), `linear-gradient()`, `radial-gradient()` (`circle`/`ellipse`, an extent keyword or explicit radii: one length for a circle, two lengths or percentages for an ellipse), `repeating-linear-gradient()`, `repeating-radial-gradient()`, `conic-gradient()` (`from`, `at`, stops at angles or percentages), `repeating-conic-gradient()`, `url()` images (loaded as an `img`'s `src` is; `image-rendering` applies), `border`, `border-width`/`-color`/`-style` (`solid`, `dashed`, `dotted`, `double`, `groove`, `ridge`, `inset`, `outset`) per side, `border-radius` per corner, `box-shadow` (outer and inset), `outline`, `outline-width`/`-style`/`-color`/`-offset`, `opacity`, `isolation` (`auto`, `isolate`; see Opacity), `filter` (`blur()`, `brightness()`, `contrast()`, `drop-shadow()`, `grayscale()`, `hue-rotate()`, `invert()`, `opacity()`, `saturate()`, `sepia()`; see Filters), `color`, `clip-path` (`url()`, `inset()`, `circle()`, `ellipse()`, `polygon()`, `path()`) |
| Text | `font` (style, weight, size, line height and family), `font-family`, `font-size`, `font-weight`, `font-style`, `line-height`, `text-align` (with `-webkit-left`, `-webkit-right`, `-webkit-center`), `direction` (`ltr`, `rtl`, and the `dir` attribute; sets the containing block's paragraph base as well as box order and start/end alignment), `letter-spacing`, `white-space` (`normal`, `nowrap`, `pre`, `pre-wrap`, `pre-line`, `break-spaces`), `overflow-wrap` (and `word-wrap`: `normal`, `break-word`, `anywhere`), `word-break` (`normal`, `break-all`, `break-word`; `keep-all` reads as `normal`), `text-overflow: ellipsis`, `line-clamp` (and `-webkit-line-clamp`: `none` or a number of lines), `text-fit` (`none`, `grow`, `shrink`; `consistent`, `per-line`, `per-line-all`, or Sprig's `box`; a percentage limit), `text-transform` (`none`, `uppercase`, `lowercase`, `capitalize`), `font-variant-numeric` (`normal`, `lining-nums`, `oldstyle-nums`, `proportional-nums`, `tabular-nums`, `diagonal-fractions`, `stacked-fractions`, `ordinal`, `slashed-zero`: OpenType features the font may lack), `-webkit-text-fill-color`, `-webkit-text-stroke` (`-width`, `-color`), `vertical-align`, `text-decoration` (`-line`, `-color`, `-thickness`, `-style`: `solid`, `double`, `dotted`, `dashed`, `wavy`), `text-shadow` |
| Motion | `transform` (2D: `translate`, `scale`, `rotate`, `skew`, `matrix`, with their X and Y forms), the `translate`, `rotate` and `scale` properties (applied in that order before `transform`), `transform-origin`, `transition` (`-property`, `-duration`, `-delay`, `-timing-function`, `-behavior`) on `color`, `-webkit-text-fill-color`, `-webkit-text-stroke-color`, `background-color`, `border-color`, `opacity`, `transform`, `box-shadow`, `border-radius`, `filter` and `text-shadow`, and custom properties registered with `@property`, which move whatever reads them (gradient stops included) by restyling; gradient stops themselves remain planned (see Animation) |
| Art and effects | `border-image` nine-slice, `image-tint`, `image-rendering`, `mask-image`, `mask-type`, `backdrop-filter`, SVG fill/stroke properties, and the Sprig `effect` registry with typed inputs |
| Generated content and navigation | `content` on `::before`/`::after` (strings, `attr()`, the four quotation tokens, `counter()` and `counters()`), `counter-reset`, `counter-increment`, `counter-set`, inherited `quotes` (`auto`, `none`, string pairs), `nav-up`, `nav-right`, `nav-down`, `nav-left` (local directional focus routes) |
| Misc | `cursor`, `pointer-events`, `touch-action` (`auto`, `none`, `pan-x`, `pan-y`, `pinch-zoom`, `manipulation`), `user-select` (`auto`, `none`, `text`), `visibility` |

Values include lengths and percentages, `fr` (grid), `auto`, numbers; `calc()`, `min()`,
`max()` and `clamp()`; colors as `#rgb`, `#rrggbb(aa)`, named colors, `rgb()`, `hsl()`, `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()`, `color()` in CSS Color 4's predefined spaces, `color-mix()` and relative colors (`oklch(from var(--brand) calc(l + 0.1) c h)`), each converted to sRGB once as it's parsed and gamut mapped as CSS Color 4 maps it;
`var(--name, fallback)` and custom properties for theme tokens. Every supported property also takes the CSS-wide
keywords `inherit`, `initial`, `unset`, `revert` and `revert-layer`, alone as its value. Shorthands apply the keyword to each
longhand, in cascade order. `inherit` copies the parent's computed value (relative lengths become pixels,
percentages remain percentages); `initial` restores the property's initial value; `unset` inherits inherited
properties and initializes the others. On custom properties, `initial` removes the value, enabling a `var()`
fallback; `inherit` and `unset` inherit it. `revert` discards the current origin for that property: author
rules, inline styles and SVG presentation attributes roll back to user then user-agent rules; user rollback
falls back to user-agent rules, and user-agent rollback
falls back to inheritance or the initial value. Rollback happens after shorthand expansion and variable
substitution, before computed values, so lower-origin em lengths use the element's final font size. The same
rules apply to generated content and keyframes (animations belong to the author origin for rollback).
Inherited custom-property references resolve on their parent, so changing a dependency on a child cannot
change an inherited token's meaning. Sprig has author, user and user-agent origins. Normal declarations prefer author over user
and user-agent rules; `!important` reverses that order. Inline styles win within the author origin at the same
priority. Shorthands expand before priority is applied, so an important border side or corner does not protect
the others. Custom-property importance selects its token value; it is neither inherited nor transferred into a
property consuming `var()`. Invalid substituted values compute to `unset`, rather than exposing a losing rule.

Hosts add preference/accessibility sheets through `Document::set_stylesheet_with_origin` or
`sprig_document_set_stylesheet_origin` (`SPRIG_ORIGIN_USER`); the existing setters add author sheets. Replacing
a named sheet can change its origin. Important declarations outrank keyframes, while transitions still run
between important computed values. `!important` inside keyframes is invalid and reported. A named animation
keeps its clock, pause state and events even when every property is overridden, without keeping dummy paint
tracks. The host's `is_animating()` also accounts for pending subscribed animation events.
These rules follow [CSS Cascade](https://www.w3.org/TR/css-cascade-5/#importance) and
[CSS Animations](https://www.w3.org/TR/css-animations-1/#animations).

The standard [`all` shorthand](https://www.w3.org/TR/css-cascade-5/#all-shorthand) accepts `initial`, `inherit`,
`unset`, `revert` and `revert-layer`. It resets supported longhands, including Sprig additions, while preserving `direction`
and custom properties (`unicode-bidi`, also excepted by CSS, is not implemented). Its longhand set is derived
once from the property registry, deduplicating aliases and overlapping shorthands. Priority, origin rollback
and later declarations apply per longhand. `all: initial` also removes user-agent defaults such as a div's
block display; use `all: revert` to retain lower-origin defaults.

**Cascade layers.** `@layer reset, theme;` establishes first-declaration order, and `@layer theme { ... }`
adds rules to a named layer. Anonymous blocks create distinct layers. Nested blocks and dotted names refer
to the same hierarchy; names are case-sensitive and merge across sheets only within the same origin.
Unlayered rules follow explicit layers; each parent layer has an implicit tail after its sublayers.
Normal declarations prefer later layers; important declarations prefer earlier ones. Inline styles retain
precedence over rules of the same importance. Specificity and source order decide ties within a layer.

`revert-layer` removes the current layer for that property, including declarations between its normal and
important positions. An important inline rollback removes inline styles and the animation origin while
preserving stylesheet important declarations. Rollback can expose lower layers, SVG presentation hints or
lower origins, then defaults to inheritance/initial values. Custom properties, pending `var()` values,
shorthands and pseudo-elements use the same resolver. Named `@keyframes` collisions follow normal origin,
layer and source order. Inside a keyframe, `revert-layer` restores the underlying author value; `revert`
still rolls back the author origin.

Layer order and winning animation names are indexed when sheets change. Element updates reuse those ranks;
animation lookup does not reconstruct layer order. Replacing a sheet rebuilds both indexes and restyles.
The layer parser uses an explicit stack. Layer names accept CSS escapes, including dotted paths with escaped
segments; reserved keywords are checked after decoding. `@supports` groups participate only when their
conditions are true. Media groups retain repeated layer declarations and establish order from active
declarations at the current viewport. Layers declared in `@container` blocks order as if unconditional, as
CSS has them. `@import` and shadow-tree encapsulation remain outside this implementation; unsupported groups are diagnosed and their contents do not establish layer order.
These rules follow [CSS Cascade 5](https://drafts.csswg.org/css-cascade-5/#layering).

**Nesting.** [CSS Nesting](https://drafts.csswg.org/css-nesting-1/) is flattened before a sheet is read, so the
cascade, the rule index and restyles see only flat rules. A nested rule becomes a rule of its own after the
declarations before it; the declarations after it become another rule of the parent's selector, as CSS's nested
declarations rules do. `&` is the parent's selector list as `:is()`, or the parent itself where that matches the
same elements with the same specificity (one selector, leading the nested one). Nested `@media`, `@supports` and
named `@layer` blocks wrap each rule they hold. Rules nest 30 deep at most (`nesting-too-deep`), and a nested selector grows to 4096 tokens with its parents' at most (`nested-selector-too-long`: each `&` copies them); nested at-rules
of other kinds, and an anonymous `@layer` that would make a layer per rule, are errors (`invalid-nested-at-rule`).
A sheet with no rule inside a rule isn't rewritten.

**Feature queries.** `@supports (display: grid) { ... }` evaluates declarations using the same parser as
ordinary rules, including supported values, CSS-wide keywords, custom properties, `var()` syntax and a
trailing `!important`. Unsupported properties or values return false. `selector()` tests one complete
selector; unsupported branches inside forgiving `:is()`/`:where()` also make the query false. This follows
[CSS Conditional 3](https://www.w3.org/TR/css-conditional-3/#at-supports) and
[Conditional 4](https://www.w3.org/TR/css-conditional-4/#at-supports-ext).

Conditions accept `not`, `and` and `or`, with parentheses required when mixing operators. Balanced unknown
future functions or parenthesized syntax evaluate false; malformed conditions are diagnosed. Condition
parentheses and nested group blocks use explicit storage rather than Rust recursion. Feature queries are
static: parsing keeps active rules at their original source position, and omits inactive branches before
indexing layers, selectors and animation names. Replacing a sheet rebuilds those indexes. There is no
browser CSSOM retaining inactive rules, and no runtime `CSS.supports` API or font-format/technology queries.
The result describes the supported parser subset; documented layout and rendering differences still apply.

Custom properties and pending substitutions now share structural validation: malformed delimiters, bare
`--` names, invalid `var()` arguments, and stray declaration-level `!`/`;` are rejected before cascading.
A valid unresolved `var()` remains a supported declaration and is resolved at computed-value time.

**Registered custom properties.** `@property --name { syntax: ...; inherits: ...; initial-value: ... }` is kept
per sheet with its layer and media group, as `@keyframes` and `@counter-style` are, and the last valid rule in
cascade order (origin, layer, source order) wins; hosts register them with `Document::register_property`, which
wins over the sheets. Syntaxes are `'*'`, the data types `<length>`, `<number>`, `<percentage>`,
`<length-percentage>`, `<color>`, `<angle>`, `<time>`, `<integer>`, `<resolution>` and `<custom-ident>`, and
keywords, as `|` alternatives with `+` (space) and `#` (comma) multipliers. `syntax` and `inherits` are
required, and `initial-value` is too unless the syntax is `'*'`; it must be computationally independent (no
`em`, no `var()`). An invalid rule is dropped with `invalid-property-rule` (or `unsupported-property-syntax` for
`<image>`, `<url>`, `<string>`, `<transform-function>` and `<transform-list>`); an unknown descriptor is a
warning. Registered values are computed and stored as canonical text with the unregistered ones (lengths in px,
angles in deg, times in s, colors as `rgb()`), so `var()` substitution reads both alike and unregistered pages
pay nothing: the custom-property phase runs for an element only when it declares one, when what it inherits
lacks a registered value or holds a non-inheriting one, or when it has samples. A value that doesn't match its
syntax at computed-value time is the inherited (inheriting) or initial value, reported as
`invalid-registered-value`.

Transitions and keyframe animations of them aren't GPU tracks: each update samples the running ones at the
clock's time and restyles the elements whose samples changed (their descendants follow when what they inherit
changed). A sample stands in for the element's own value in the cascade: a transition's wins over `!important`
declarations, an animation's doesn't. Restyles for samples aren't changes of style, so they never start
transitions; after the restyle that a real change caused, new tracks are sampled and their elements restyled
again in the same update, so a frame never shows a transition's end value before it starts. Fresh frames compute
with the same samples, so live and fresh frames match at any clock time.

**Media queries.** `@media` implements screen/all media types, viewport `width`, `height`, `aspect-ratio`
and `orientation`, host preferences `prefers-color-scheme` and `prefers-reduced-motion`, input capabilities
`pointer`/`hover`/`any-pointer`/`any-hover`, and output `resolution`. Width, height, aspect ratio and resolution
accept boolean, colon, `min-`/`max-`, and range forms,
including `400px < width <= 800px`. Orientation accepts portrait/landscape; a square viewport is portrait.
Comma-separated queries, `not`/`only` media modifiers and nested `not`/`and`/`or` conditions follow
[Media Queries 4](https://www.w3.org/TR/mediaqueries-4/). Unknown features retain the standard third truth
value under negation; unknown media types are false. Invalid list entries become `not all` without discarding
valid sibling entries. Unsupported/invalid features and malformed queries are diagnosed.

Queries compile once to a flat expression arena; evaluation, nesting and destruction do not recurse.
Dimensions use CSS pixels from the host's viewport, including fractional breakpoints. `auto_height` does not
change the queried height: queries use the supplied viewport, never resulting content height. Nor does it
change the initial containing block: the root's percentage heights and positioned boxes resolve against the
supplied height, as in a browser's window, and only the page's own size grows to fit its content. Font-relative
values use Sprig's initial 16px font and normal line height, independent of author/root styles. Other length
units and math use the existing length resolver, with its documented font-metric and viewport-unit limits.

The retained rule index stores effective results of whole sheets and nested groups. An unchanged media environment
needs no query work; a change evaluates queries once and rebuilds selector dependencies, layer order and keyframe-name
winners only when a group's effective result changes. Active groups restyle document elements, update
generated content and animation tracks, and start normal transitions. A fresh frame at another size uses
an independent index. Lower-level users supply `style::media::Environment` to `RuleIndex::new` and call
`update_media` before cascading after any media environment change; a true return requires restyling and animation refresh. `Document` handles
this automatically, including C hosts using document update/frame APIs.

`<style media>` and stylesheet `<link media>` use the same query list, combined with any nested `@media`.
Missing or empty attributes match all media. Linked resources load even when inactive so resizing needs no
resource reads. Each occurrence keeps its owner and tree order, including repeated links to the same source;
`set_stylesheet` reloads every occurrence under that name while preserving their individual conditions.
Moving or removing an owner reorders or removes its sheet; ordinary element moves do not rebuild sheet order.
Changing/removing `media` through `Document::set_attr` or `sprig_document_set_attr` takes effect at the next
update and starts transitions normally. Lower-level condition edits call `RuleIndex::invalidate_media` before
`update_media`. Invalid queries are diagnosed; runtime values use their own diagnostic source.
This follows the [HTML stylesheet media model](https://html.spec.whatwg.org/multipage/semantics.html#attr-style-media).

**Host preferences.** `Document::set_media_preferences(MediaPreferences)` supplies `ColorScheme::Light`
or `Dark` and a `reduced_motion` boolean. Defaults are light and no reduced-motion preference. Following
[Media Queries 5](https://www.w3.org/TR/mediaqueries-5/#prefers-color-scheme), light includes no expressed
color preference; `(prefers-color-scheme)` is true for either value. Reduced motion accepts `reduce` and
`no-preference`; its boolean query is true only for `reduce`. Both features are discrete: min/max and range
comparisons are invalid/unknown, including under negation. They work in nested queries and sheet attributes.

The application supplies platform settings or its own overrides on the document-owning thread. The core
does not poll the OS, infer preferences from the page's colors, recolor controls, or suppress animation
globally. CSS chooses the response, for example `@media (prefers-reduced-motion: reduce) { .pulse { animation: none } }`.
`keep_state_from` preserves preferences across reload; unchanged effective query results keep the rule index.
`window::Options::media_preferences` optionally overrides initial document preferences; `None` preserves them.

```rust
doc.set_media_preferences(sprig::MediaPreferences {
    color_scheme: sprig::ColorScheme::Dark,
    reduced_motion: true,
});
```

```c
SprigMediaPreferences preferences = { SPRIG_COLOR_SCHEME_DARK, true };
sprig_document_set_media_preferences(doc, preferences);
preferences = sprig_document_media_preferences(doc);
```

C rejects unknown color-scheme constants without partially changing preferences. These APIs were added without
changing ABI version 5; the current render contract is ABI 12. Low-level query/index/keyframe lookup APIs accept
an environment or a viewport tuple using
default preferences, no pointing devices and 1dppx resolution. The viewport used for media evaluation must match the cascade viewport.

**Input capabilities.** `Document::set_media_input(MediaInput)` and `sprig_document_set_media_input`
supply the primary `PointerAccuracy` (`None`, `Coarse`, `Fine`), its `hover` capability and the aggregate
`any_coarse`, `any_fine`, `any_hover` flags. Defaults report no pointing devices. The primary device can
be touch or keyboard while a secondary mouse remains available. Both aggregate pointer accuracies can
match simultaneously; `any-pointer:none` matches only when neither does. `any-hover:none` means no device
can hover. These discrete queries reject range/min/max syntax. Actual pointer events and `:hover` state
remain independent. Hosts choose capabilities, including accessibility overrides; Sprig does not infer
them from the last event. `window::Options::media_input` optionally supplies initial capabilities.
See [Media Queries 4 interaction features](https://www.w3.org/TR/mediaqueries-4/#mf-interaction).

**Output resolution.** `Document::set_media_resolution` accepts a `MediaResolution`, constructed with
`MediaResolution::dppx(value)` for positive finite output pixels per CSS pixel, including zoom;
the constructor returns `Option`. Core documents
default to 1dppx. `MediaResolution::INFINITE` describes resolution-independent output. Queries accept
`dppx`/`x`, `dpi` (96 per dppx), `dpcm`, and `infinite`, including negative numeric comparisons as required
by [Media Queries 4](https://www.w3.org/TR/mediaqueries-4/#resolution). Absolute `calc`, `min`, `max` and
`clamp` fold at parse time with typed number/resolution arithmetic, bounded to 32 nested levels and f32
precision. Other dimension types and math functions are diagnosed. Numeric infinity is clamped to the
representable range; the `infinite` keyword is distinct. NaN math becomes zero at the calculation boundary.
The Chrome version checked rejects negative resolution syntax and `infinite`; Sprig follows the standard
here. These differences are recorded separately from browser-matching checks.

C updates automatically use their validated scale for resolution. `sprig_document_set_media_resolution`
overrides it: positive finite dppx or positive infinity are accepted; zero restores automatic scale, and
invalid values leave state unchanged. `sprig_document_media_resolution` reads the current effective value.
This changes media queries only, not layout or rendering scale. The window host similarly uses its scale
unless `Options::media_resolution` overrides it; the web playground uses requested device scale, before
any canvas quality cap. Physical screen DPI remains a separate measurement. Input capabilities and
resolution survive document reload, including the C override. Environment changes use the same cached
query masks, sheet conditions, keyframe refresh and incremental/fresh behavior as viewport changes.

This is a responsive screen subset: other preference/display features, print rendering and browser
CSSOM/matchMedia remain unimplemented. Container queries are separate (below). OS preference and input-capability detection are the
host adapter's responsibility.
Dynamically inserting/cloning style/link nodes, editing style text, or changing a link's href/rel does not load or
reparse a sheet; hosts currently use the stylesheet setters for those updates.

Nested `@supports`, layers and keyframes work inside media groups, and media groups can occur inside
supported layers and feature-query groups.

**Container queries.** `container-type: size | inline-size` makes a box a query container (with style
containment, and size containment in the axes it answers), `container-name` names it and `container` sets both.
`@container [name] <condition>` takes the media grammar's `not`/`and`/`or` over size features (`width`,
`height`, `inline-size`, `block-size`, `aspect-ratio`, `orientation`, min/max and ranges), and nests in other
groups, in itself and in style rules. A sheet keeps its container groups like its media groups, each rule naming its
innermost; a nested group refers to the one it's in. Rules in groups are indexed as any other, and a group is
evaluated only for an element whose selector matched: against the nearest ancestor (the element itself, for a
pseudo-element's rule) whose type answers the axes the query reads and that has its name, from that container's
content box in the last layout. With none, the query is unknown and doesn't hold, even under `not`. A matched set
is what styles are shared and reused by, so the answers go with it.

The rule index keeps the containers a layout left. After a layout, a frame compares them with the ones its styles
were matched against; a container whose answers to the sheets' groups changed, or that became or stopped being one,
is restyled with its subtree matched again, and laid out again, until none changes (at most eight layouts). Size
containment keeps a container's size independent of what's in it, so this settles: one more layout per level of
containers whose answers changed inside others whose answers changed. A fresh frame starts with no containers, a
live one with the last frame's, and both settle on the same styles. A page without `@container` rules doesn't
collect containers at all.

**CSS escapes.** Names, keywords, function names and dimension units accept simple escapes and one-to-six
hexadecimal digits with an optional whitespace terminator, following [CSS Syntax](https://www.w3.org/TR/css-syntax-3/#escaping).
Escaped punctuation does not become a selector separator or a block delimiter. An ID starting with a digit
must escape that digit: `#\31 23` selects `id="123"`, while `#123` is an invalid selector. CSS strings and URLs
share the decoder, including escaped Unicode and string line continuations. Null and invalid Unicode escape
values become U+FFFD. CRLF is one newline for escape termination; backslash-newline is invalid in names.

Tokens keep their source spelling and byte spans for diagnostics. Shared name/keyword helpers decode at
parser boundaries; ordinary names remain borrowed. Stored class/ID, custom-property, layer, animation, font
and grid names use their decoded values and preserve case where the grammar requires it. Variable detection
also recognizes escaped `var()` functions, including inherited custom-property references. Live class changes
and directional navigation use the same decoded identity as markup. Tests escape names throughout all sample
stylesheets and compare display lists, and compare escaped/ordinary values for every supported property.
This extends the supported CSS grammar; it does not implement every CSS Syntax recovery rule or every CSS module.

Length syntax needs a separate qualification: `ex`/`ch` are approximated as 0.5em, `cap` as 0.7em and `ic` as
1em, with corresponding root-font forms. Small/large/dynamic viewport units share the one host viewport.
Container units are of the nearest query container's content box on their axis, from the last layout (see
Container queries), and of the viewport on an axis with none, as in CSS. Logical viewport and container axes map
to width/height: accepting their names does not implement multiple viewport sizes or writing-mode-aware axes. See
[the length parser](../crates/sprig-style/src/values.rs).

Math functions fold at parse to a plain length when they have one unit, and otherwise to an interned program. Units
that aren't percentages resolve when the style is converted for layout. One with a percentage goes to sprig-flow as a
handle: a linear one (pixels plus a fraction of the basis, which is most) carries both numbers in the handle, so
resolving it is a multiply-add; any other names an entry in a per-element list that layout keeps beside the tree.
Viewport units are pixels in layout's styles, so a resize converts again the styles of the elements that have
them, and nothing else.

Media queries support the responsive screen subset above. `display: table`
is deliberately unsupported. The milestones below distinguish planned features from the implemented subset.

## Performance rules

- **Reuse an unchanged frame.** Clean stages retain their results. A host can avoid requesting redraws when
  nothing needs them; the default window pipeline still processes input, deltas and presentation. Animations,
  custom effects and host content can require work even without style/layout damage.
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
- **Reuse memory within retained capacity.** Growth, first use and rebuilds can allocate. Shaping entries, leaf contents, layout results and computed styles that a
  pass replaces are kept and filled again by the next, once nothing else holds them. Layout's working lists come
  from per-thread pools. A display list's glyphs are all in one buffer, each glyph run a range of it: a patch
  rewrites a run in place when it has as many glyphs as before and adds it at the end otherwise, and the list is
  built again (without the glyphs no run holds) once those are more than its runs hold, and more than 16k.
- **A big sheet that many documents use is parsed once.** A sheet of 2 KB or more is looked for by its text,
  offset and origin among the ones open documents keep (`parse_sheet_shared`). The first document parses it as
  usual; the second parses it again with a table of names of its own and keeps that; each later one copies it,
  interning its names in the order parsing would and moving the selectors' atoms into its own, with its own source
  on the sheet and its diagnostics. Rules share their declarations (`Rule::declarations` is an
  `Arc<[Declaration]>`). The parse goes with the last document keeping it, and a reload is a new text. Tests check
  that a sharing document draws, reports and interns what one parsing the text alone does.
- **Paint and render records are retained.** Supported patches upload changed ranges, and supported scroll
  splices append new records while preserving draw order. Children added to or taken out of a box that isn't a
  scroll container (a feed's lines, text written into an empty element) splice too: the box is drawn again
  whole, with all it holds, in place of its run of commands (one that drew nothing goes in where the layout's
  paint order puts it). A box whose subtree isn't one run of the layout (a child lifted out by `z-index` or out
  of flow) or that holds a scroll container rebuilds. Changes outside these paths rebuild; retention does not
  mean every mutation is a small upload.
- **Eligible plain text edits skip surrounding layout.** A single-style, single-line run that still fits its
  retained layout can reshape and replace glyphs directly. Fixed box size alone is not sufficient: decorations,
  strokes and other rich-text cases take the general paths. Live numbers are
  where immediate-mode UIs are strongest, so this path has its own benchmark.
- **Measured in CI.** See Benchmarks.

## The GPU scene

Sprig keeps a retained scene on both CPU and GPU. The render core builds and patches it on the CPU; shaders
sample its records and supported animation tracks when drawing. This is a retained instanced renderer, not a
GPU compute layout/culling pipeline.

**Core and backends.** Everything but the GPU calls is in `sprig-render`, which knows no GPU API: it builds and
patches the records, packs the atlas (its coverage waits in memory, as rectangles), plans the passes and their
textures, and lists every write as a byte range of its own copy of a buffer, with the room each buffer needs. A
backend owns GPU buffers, textures and paint/effect pipelines: it grows what the core says to, copies the writes, and
replays the passes. `sprig-wgpu` implements this contract; Lumina uses its own bindings and translated shader
math. Other engines must supply a backend. A write names a range in the core's retained CPU data; consume or
copy it before a later mutation invalidates the borrowed data. See [engines.md](engines.md).

**Drawing less of each item.** The paint shader is one big fragment shader, and its size costs every fragment:
on an Intel Arc iGPU, a fill drawn by it takes about twice what a shader of only fills takes, though the work
done is the same. So `sprig-wgpu` draws long runs of plain items (fills, one-color glyphs and gradients sampled once
a pixel, which is all but repeating linear ones and those with gaps between their tiles; untransformed, in no clip
the shader tests: `RenderCore::runs`) with a second pipeline whose fragment shader is only that,
`sprig_plain_fragment`. A run shades at least `PLAIN_RUN` fragments first: a pipeline switch drains that GPU, so
small runs between other items stay with the page's shader (switching for every run cost more than it saved on a
table page). The page's shader (`sprig_page_fragment`) has no code that covers paths from their edges either:
those loops took registers that slowed every fragment of a page by about a third, paths or not. Paths covered
from their edges draw with a shader of their own (`sprig_path_fragment`), items in a clip path with a part
covered from its edges with the whole one (`sprig_fragment`), and a filter's passes with theirs;
`RenderCore::runs` says which (`Shading`). Instance ranges are drawn with ten vertices from vertex 4, a ring around a border's inside, around
the box an outer shadow is cut out around, or around the middle of an inset shadow's hole, so those insides aren't
shaded at all. An inset shadow draws nothing where less than a 512th of it is left, on the GPU and the CPU alike
(that moves no 8-bit channel by half a step); five blurs inside its hole, clear of its largest corner, less is
always left, so that middle is its ring's hollow. A hollow is the inside clear of its rounded corners across or
down, or in from every side to where each corner's curve is at 45 degrees, whichever is biggest: a round dial's
shadow then skips the square inside its circle, where the band between its corners would be empty. On an Intel
Arc, that took the HUD example from 3.09 to 2.97 times `sprig capture --gpu-time`'s fixed reference.

**What's resident:** instance records (one per fill, border, shadow or individual glyph, each compact and fixed-size),
transforms (one per node that has or animates a transform, with its parent's index), clips, animation tracks,
gradient stops, and glyph/image/path atlases owned by the render core. A record refers to its transform and
clip by index, and supported animated fields can refer to tracks instead of holding fixed values. A record is in three parts: 32 bytes every
instance has (its rectangle, kind, clip, transform and one more word), its color in a buffer of colors alone, and
for anything but a plain glyph 64 bytes more in a storage buffer that the extra word indexes. A text glyph's extra
word is its atlas corner, so it is 36 bytes, and a page of changing numbers uploads little more than a third of
what a single wide record would cost. Spaced images/gradients append a second 64-byte record for their gaps;
ordinary tiles do not allocate it.

**3D transforms in perspective draw directly.** A `Cmd::PushProjection` is a transform record like a
`PushTransform`'s: it holds the projective inverse whole (`t.w` = 2), composed with the transforms around it (and
inside it: a 2D transform in a projection, or a projection in a projection, multiplies the 3×3 maps). The vertex
stage draws an instance's rectangle, grown by how far its antialiasing reaches (the inverse's Jacobian at its
corners, in local units), through the forward map as homogeneous positions, so the rasterizer clips it where it
passes behind the eye (back faces aren't culled: one turned past edge-on shows its back). The fragment stage takes
the pixel's center back through the inverse to local coordinates, and every kind evaluates there as it does
without a projection: edges, rounded corners, borders, shadows (blurred in the box's own units), gradients and
images are exact at every depth, perspective-correct by construction. Antialiasing uses the inverse's Jacobian
at the pixel (an edge's local distance divided by a device pixel's length along its normal), repeating gradients
and tile gaps use the same Jacobian as their footprint, and text in perspective draws from distance fields
whose sharpness follows the Jacobian's scale, so edges stay sharp near and far. The CPU reference does the same
math per pixel (`Xf::persp`, `vector::projective_frame`), skipping pixels outside the grown rectangle or
behind the eye as the quad does. A projection whose contents read or write page pixels as they are (filters,
backdrops, clip paths, canvases, effects; `projection_layers`) still draws into a layer at its flat place and is
resampled through the projection, and so do the projections around it. A changed projection patches by rewriting
its record and composing those inside it again, as a changed 2D transform does.

**3D scenes are sorted when the list is built.** A box with `transform-style: preserve-3d` that nothing flattens
(`ComputedStyle::preserves_3d`: overflow other than visible, `contain: paint`, opacity below 1, `filter`,
`backdrop-filter`, `clip-path`, `mask`, `isolation: isolate` or an effect draw it flat) starts a scene
(`sprig_paint::scene`): its boxes are planes, each through its own matrix after those of the planes holding it,
and a plane that preserves 3D itself carries the scene on. The builder sorts the planes back to front with a BSP
tree in f64, in the projected space after each plane's perspective (the viewer looks down z from +∞): what of
each plane is behind the eye (w at or below the near limit) is cut away first, planes seen edge on or turned away
with `backface-visibility: hidden` are dropped (the planes they hold aren't), coplanar planes keep the boxes'
order, a plane that draws nothing of its own (`ScenePlane::hollow`: it carries the scene on, with no background,
border, shadow, outline, text, content or track other than its transform, as a cube's own box) is sorted but never
split along, and a plane crossing the splitting plane is cut in two along it (past 2048 pieces, sorted by where most of
it is). It then draws each piece directly, as any box in perspective: a `PushTransform` or `PushProjection` of the
plane's matrix around the plane's own commands, no layer, inside a clip path of `ExactShape::Cut` parts where it
was cut. A cut is a convex polygon whose edges each cover pixels their own way (`CutEdge`), a pixel taking the
least its edges give it. Where the splitting plane draws along the cut (its extent, a pixel wider, reaches the
line), the line is where the two planes cross and is drawn smooth: the piece drawn first takes every pixel the line
touches (`Grown`) and the piece drawn after antialiases its edge over it (`Smooth`), so the crossing is antialiased
and nothing under shows through. Past where it draws, both pieces take pixels by their centers (`Whole`), so a
see-through plane's pieces meet with no seam and nothing drawn twice. The clip's own sides are put 512 px past
what the plane draws. The renderers know nothing of 3D. A
plane's commands are made for its first piece and copied for the others (`PaintIndex::copies`), whose animation
ties follow the first's. The index keeps each scene drawn (`DrawnScene`): its run of commands, the space it's
drawn in, and its sorted, cut planes. A change to anything in a scene, or to a plane's matrix (a transition or
animation of a plane's transform included), or to an element holding one, draws the outermost scene it's in again
whole as a patch's redraw does (`redraw.rs`): sorted and cut again, its old places in the index forgotten, the rest
of the page patching as usual. When the scene draws as many commands as it did (a turning cube), they're written
over the old ones in place and only those that differ are reported changed, so a renderer patches its records:
transforms and projections rewritten, and a changed cut's program written over its old one (a clip path whose
inside opens only transforms and projections drawn directly is patched as one holding only draws). A hollow plane
that draws nothing takes no place among the commands, so a cube's faces, drawing as many commands each, keep the
same kinds of command in the same places whichever order they sort in, and a renderer patches them in place;
otherwise the run is spliced. A scene in a scroll container's child is drawn again the same way, in its run in
the child, the child's run growing or shrinking with it. Splices and slides keep the scenes the index has: their
runs move with the commands around them, their boxes, planes and copies are renumbered to the new layout, those
in children cut go with them, and those drawn with children added or boxes drawn again come back with them (a
renderer splices runs holding a scene's projections and cut clips in as it does any others: a projection drawn
directly is a transform record more, a cut a clip record and its program; one drawn as a pass builds again). A plane
redrawn alone (it's copied), a box in a scene whose children change, and a window whose scroll container is in a
scene (its children would go in among a plane's copies) still build the list again (`Fallback::Space3d`). Hit
testing takes the scene the index keeps and tries its pieces from the front.

**Glyph stroke coverage.** A `Cmd::Glyphs` with positive `stroke` draws a centered, miter-joined
outline in its own color; zero draws the normal fill. A fill followed by a stroke uses two commands.
Small outlines use cached coverage masks. Large or scaled outlines use a distance field generated from
the stroked geometry, including its expanded bounds, rather than widening the original field's finite
range. Mask keys include width in pixels; field keys include width divided by font size, so equivalent
scaled outlines reuse the field. CPU and GPU renderers share these shapes and retain the existing mask
and MSDF sampling shader. CSS `-webkit-text-stroke*` uses this path for ordinary HTML text, generated text,
controls and ellipses. SVG text continues to use its separate SVG `stroke` properties.

**Current division of work.** [RenderCore](../crates/sprig-render/src/render_core.rs) retains CPU copies of
instances, colors, cold records, clips, transforms, stops, globals and tracks. It builds/patches records, culls
eligible offscreen content, plans layers and passes, prepares atlas uploads, and evaluates/composes transforms
and animation parameters that the shaders do not handle. The backend uploads requested ranges and submits draws.

Shaders evaluate supported field tracks, apply transforms and clip/opacity chains, sample atlases and composite
in paint order. A frame containing only eligible GPU tracks can update just the four-byte clock; this is not a
bound on all animation or host work. Scrolling normally updates transforms and scrollbar records. Crossing a
culling chunk can splice drawing commands or trigger a full fallback build.

**Not implemented:** compute-based hierarchy composition/culling, subtree animation-cluster dispatch and 16×16
tile binning/shading. These are possible experiments, not completed milestones or committed next steps. They
would need measurements and correctness work; there is no guarantee they preserve the record format or beat the
current renderer. Ordered translucent UI cannot use a nearest-surface visibility result in place of compositing.

**Custom effects and AA.** Rust hosts register `Effect` implementations through `Document::register_effect`.
C/C++ hosts use `sprig_document_register_effect`, with typed number, length and color parameters, reach/paint callbacks
and an optional destruction callback. CSS selects the effect and supplies inputs; typed host overrides use
`set_effect_input` / `sprig_document_set_effect_input`. Effects emit Sprig shapes through `Fx` / `sprig_fx_*`,
so their drawing participates in CPU rendering and the backend's effect passes. A backend must implement those
passes; skipping them is not a supported fallback. Callback concurrency, borrowing and lifetime requirements
are documented in [the C effect API](../crates/sprig-capi/src/effects.rs).
Unreal now implements the effect pipeline too: Rust callbacks emit shape records on the owner thread and its
render graph draws those copied records with the generated shared shader. The sample registers a custom orbit
effect with typed color, radius and count inputs. [Its README](../examples/unreal/README.md#custom-effects)
describes registration and native parity coverage; this does not add arbitrary Unreal material callbacks.

Effect primitives use Sprig's analytic antialiasing. Host drawing owns its own AA: the
[Lumina sample](../examples/lumina/README.md) provides hard-edge and analytic triangle modes, with a 0.5–2 target
pixel coverage width, for both its background triangle and canvas. That switch affects the host triangle;
it does not disable or change the UI shader's coverage.

A polyline's segments are an instance each, cut where they join at the bisector of their directions, each colored
from its own signed distance. A segment's quad reaches as far as its widest half-width, glow and feather, and at a
joined end only to that bisector, a pixel past it: neighbors' quads then barely overlap, where they once covered
twice their width past each end. On an Intel Arc, the effects example's lightning went from 3.51 to 2.40 times
`sprig capture --gpu-time`'s fixed reference.

**Drawing with the host.** A game or app draws its own content in a `canvas` element's box, between Sprig's
drawing: UI, then a forward-rendered model, then more UI over it. The canvas paints a `Host` command at its content
box, in paint order with everything else, and the GPU renderer's `render_with` stops there and hands the host the
command encoder, the target, the content box (its viewport) and a scissor; the host records its own passes, with
its own pipelines and depth buffer, and Sprig draws the rest of the page on top. A rectangular canvas is drawn
straight into the target it is in, with a render pass break but no intermediate canvas texture. A
rounded canvas, or one in a rounded clip, gets a texture of its own, which Sprig composites with the canvas's
corners and clips at full antialiasing, as it does an opacity layer; so does one inside an element's `opacity`,
whose composite is faded, and in an isolated opacity layer the host draws into the layer's texture, so the layer's
opacity applies to it too. Every texture the host sees has the renderer's format.
The CPU reference asks the host for an image of each canvas's pixels and draws it the same way, so host content
is image-compared too.

**Opacity fades what's drawn; a layer is opt-in.** CSS opacity has group-compositing semantics for an element
and its contents; browsers may optimize how they implement that grouping. Sprig defaults to `PushOpacity`,
which multiplies the alpha of each draw inside it (nested ones multiply), avoiding a target for each fade.
Overlapping children show through one another: two children at full alpha, under an
`opacity: 0.5`, draw their overlap darker than a browser would. An element whose contents must fade as one (a
card whose parts overlap, a group being cross-faded) takes `isolation: isolate`, and then its `opacity` is a
`PushLayer`, drawn as CSS draws it. A color's own alpha (`rgb(0 0 0 / 50%)`) is the third kind, and touches neither.
On the GPU a fade is a record in the clip buffer: no clip, its opacity, and the transition of its opacity, if one
runs; every instance already names its clip, and the vertex shader multiplies the fades along the chain (a mask's
own drawing starts again from none, so what it masks isn't faded twice). A changed opacity rewrites that record and
nothing inside it. The CPU reference multiplies the same alphas into its coverage.

An inline element has no box to push a fade around: what it draws is spread through its block's text (fragment
backgrounds and borders, glyph runs, decoration lines, shadows, outlines), interleaved with its neighbors'. So the
text's drawing pushes a `PushOpacity` around each stretch belonging to a fading inline element, nested as the
elements are, recorded in the paint index (`TextRun::Fade`) so a patch rewrites them and a transition or keyframes
on the element tie to each. Boxes it holds (an inline-block, an image) fold the fading ancestors' opacity into
their own layer command; an animated one ties its track there, scaled by any other opacity folded in. What an
inline element can't use (transforms, sizes, filters, clip paths, masks, isolation, relative insets) is a
`sprig check` warning at its declaration.

**Clips that can't cut are skipped.** The vertex shader already cuts every quad to its clip's bounds, rounded out
to whole pixels, and a clip's bounds lie inside those around it. So a clip with no corners whose rectangle has
whole-pixel edges on the page, through a transform that only moves by whole pixels and no transition moves, covers
every pixel drawn in it wholly: the core marks its record like a fade's (`FADES`, with a mark of its own the shader
doesn't read), and the fragment shader passes it over instead of working out a coverage of 1. A game's screen
inside three `overflow: hidden` boxes then costs nothing per pixel for them. The marks follow what they depend on:
a patch that moves transforms marks the clips inside again as it bounds them, a splice marks the clips it adds, and
a view whose origin leaves whole pixels (or comes back to them) marks them all again.

**What opaque boxes hide isn't drawn.** A big fill, or a gradient whose stops are all opaque, with no corners,
transform but a move, transition or fade and only skipped clips or moved rectangles around it, covers the whole
pixels of its rectangle and its clip with full alpha. The core keeps up to 16 of the biggest such occluders (at
least 128 by 128 device pixels) and leaves out of each pass's draws the instances drawn before them, in the same
pass, that lie wholly under them in what the target shows, one or several together: the canvas color under a
full-screen sky, rows under an opaque panel. One they cover only in part, saving at least 128 by 128 fragments,
is drawn once for each of up to four rectangles of what shows of it, scissored to it (`PassItem::Trimmed`): an
editor's background between its panels, a panel around the page in it. A scissor leaves out only pixels an opaque
draw later in the pass writes over whole, so the frame is the same. A backend draws `RenderCore::draw_items`
instead of the pass's items. The C API's `sprig_core_pass_items_trimmed` gives them as `SPRIG_ITEM_TRIMMED`
items naming their rectangles in `sprig_core_pass_trims`, which `examples/c/main.c` draws scissored; its other
getters, and the batched forms, give the trimmed instances whole. Nothing is left
out of a pass with a backdrop or a custom effect, which may read what's under them, nor anything a transition
moves. Candidates are found as instances are written; what's hidden and trimmed is worked out again from the
records after every build, patch and splice and when the view changes, so a patched core draws what a fresh one
does.

**Layers share textures.** Isolated opacity layers, masks and what they mask draw into textures before they're composited,
but not one each: the render core packs the layers at one depth (how many layers enclose them) into one texture, a
rectangle each, and the backend draws all of them in one render pass, switching only the scissor and the uniforms
between them. Compatible masks/layers at the same depth can therefore share passes, and a texture pool keeps
the targets across frames. Nesting, host drawing and effect dependencies can require additional passes. A layer with a canvas in it keeps a texture of its own, as the host
drawing there may assume. Their memory is capped: once a frame's layers and masks hold
`RenderCore::set_layer_budget`'s texels (32 million to begin with, 128 MiB), an isolated layer opened after that is
drawn as a plain fade instead, overlaps showing through. This bounds those layer allocations; it is not a limit on
all renderer or host GPU memory.

**Unchanged layers are kept.** A layer target is drawn again only when one of the passes drawn into it changed since
the last frame (`RenderCore::passes_changed`, by target `RenderCore::targets_changed`); otherwise its texture still
holds what it drew, and the frame composites that. Writes note the records they change; a build changes everything,
and an atlas upload changes the passes that read the atlas (text, fields, masks). A layer pass reads its instances,
their colors, cold records and stops, the clips, fades and clip programs around them, the transforms all of those are
in, and its uniforms. When a write touches any of them, those words are compared with what the pass read last time,
so a patch that writes a whole buffer again changes only the passes whose part of it differs. A pass also changes
with its items, rectangle, hidden instances and the layers it composites. A pass that follows the clock in the shader (an
instance or fade a transition sets) or draws what isn't in the records (a host's canvas or image, an effect, a
backdrop) is drawn every frame, as are backdrops' passes. What the core works out from the clock itself (moving
transforms, rounded clips' corners, animated filters) it writes, so a static layer, such as a game's projected
floor, is kept while the page around it moves or scrolls. Nothing more is held than the textures the pool already
keeps, so `set_layer_budget` caps the same memory. Pool textures are given out again only by a full build, which
draws every target.

**Filters are passes the size of the element.** `filter` draws the element into a layer of its own, covering what
it draws, grown by as far as the filter carries it and cut to what can show. The element isn't clipped or faded
there by what clips it: the result is, when it's composited. Each function is a 4x4 matrix over premultiplied
color, as CSS defines them, except `blur()` and `drop-shadow()`. Both functions take the Gaussian standard
deviation as their blur length; `box-shadow` instead takes a blur radius, twice that value. Linear steps commute with a Gaussian blur, so a
run of them between drop shadows folds into one blur (sigmas add as squares) and one matrix. The matrix rides on
the composite that reads the run's last pass, so `filter: grayscale(1)` is one layer and one composite. A blur
is two more passes, along x then y, each reading the one before (taps out to three sigmas, 512 pixels at most),
and a drop shadow is a pass that composites the content blurred and moved, in its color, and the content over it.
A blur of four sigmas or more (up to the 512-pixel cap) runs at a half, quarter or eighth of the size (factor
2 from 4, 4 from 14, 8 from 32 sigmas): two passes shrink the source through a tent filter two factors wide,
along x and then y (2f taps a pixel each, where one pass in both directions takes 4f²), the two blur passes run
there with the sigma left once the tent and the bilinear grow are counted (each adds a variance of f²/6 + 1/12),
and the composite that reads the result grows it back bilinearly as it draws (`LAYER_GROW`), with no pass at full
size; only what can't read it shrunk (another blur after it, a drop shadow's content) gets a pass that grows it
back. The factors keep the result within about a level of 8 bits of the exact blur. An animated blur runs a
chain of passes for each level its sigmas reach (sized by the largest sigma of that level), all drawing into one
full-size pass; each pass carries the sigma and its chain's level (`BLUR_GATED`), and the vertex shader draws
only the chain whose level the sigma has now, so a clock tick still uploads only the clock, the level follows the
sigma alone (nothing pops back and forth), and a blur growing from nothing runs shrunk once it's big. The blur
passes and the composites growing them back draw with a fragment shader of their own (`sprig_filter_fragment`),
so the paint shader everything else draws with keeps its code. (The paint shader still holds a copy of the blur
case: without it, the Intel Arc driver compiles code 3 to 10% slower for every page.) Values are clamped once per run, where browsers clamp after each function: a difference only
where a run pushes a channel past its range and back. The CPU reference draws the same steps with exact taps at
full size, including input outside the requested image that a filter brings into view.

`filter` and `backdrop-filter` transitions and keyframes interpolate each function's arguments before combining them. Shorter lists
pad with the matching identity functions; incompatible function orders switch at the midpoint of a keyframe
segment or a transition with `transition-behavior: allow-discrete`. With normal transition behavior they change
immediately. Animated passes keep textures covering the animation's largest reach, including
easing overshoot. A clock tick changes parameters without rebuilding the element's drawing or reallocating its
targets. Single blur sigmas and drop-shadow geometry use GPU tracks; color matrices and runs combining several
blur functions are evaluated by the render core into retained records. A blur-only animation with one blur per
run uploads only the four-byte clock. Starting, replacing or stopping a filter track can rebuild the pass graph.
A patch that changes only a still filter's parameters (a restyle, or a Lottie effect's tick) rewrites its records in
place when its passes still fit them, and otherwise rebuilds it with room for the next change.
Animated backdrops retain the same envelope and parameter program, with the copy and filter passes kept late
at their ordered backdrop boundary. They read the current target on every draw, including after source content
changes. A clock-only blur backdrop also uploads just the four-byte clock. Starting/stopping or replacing a
track can rebuild the pass graph; color functions and multiple blurs per run retain the shared render-core
evaluation path. The CPU reference redraws animated filters fully to clear old extents. The C render core and
engine backends consume the existing records and backdrop pass protocol; no shader or C ABI extension is needed.
The [browser oracle](../crates/sprig-document/src/tests/data/backdrop-animation-browser.md) checks 55 values,
including all supported functions, identity padding, discrete changes, relative lengths and easing overshoot.
This follows the [Filter Effects 2 draft](https://drafts.csswg.org/filter-effects-2/#BackdropFilterProperty),
which delegates interpolation to Filter Effects 1. Backdrop-root semantics retain the limits described below.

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
attributes), and the opacities multiplied into the stops.

**Paths from their edges.** Both renderers cover a shape exactly, per pixel, from its edges, with nothing
rasterized ahead (sprig-paint `edges`, paths.wgsl; the GPU runs the CPU's math in its order of operations). Its
curves become quadratic Béziers (a cubic split until each piece is within 0.02 of a device pixel; a fill's split
where they turn in y), and they go into a program in the stops buffer, binned into tiles 16 device pixels across
at the scale the shape is drawn (at most 32 a side, halved down to 4 pixels while a tile lists too many). Each
tile lists the edges within a pixel of it and, for a fill, those beside it that cross some of its rows, with the
winding number of those that cross all of them counted ahead, along a ray toward whichever side lists fewer. A
pixel reads its tile's entries: the winding number at its center, counted exactly over lines and curves (a
curve's crossing from its quadratic), says whether it's inside, and the nearest edge that bounds the fill (on
the side the winding number says), its distance carried into device pixels through the transform's Jacobian at
the pixel, clamped to the pixel's footprint, covers it as a straight edge would (the trapezoid area clip edges
use). A curve's nearest point is the root of a cubic, in closed form, polished by two Newton steps. A stroke is
the union of its pieces: each line's or curve's body (round where it meets the next, cut flat for a bevel or a
miter past its limit), each miter join's wedge, and butt, round or square caps at the ends of open subpaths, so a
translucent stroke that crosses itself isn't darker there; one thinner than a pixel is covered as a band across
its nearest centerline. So a drawing stays sharp at any zoom, turn or perspective. The GPU draws it as one
instance over the rectangle its program covers, the paint (a color, or the gradient's matrix and stop range)
where a glyph's would be. A pixel in a tile no edge reaches is inside or not by the tile's winding number alone,
and one wholly inside a piece of a stroke at least half a pixel wide is covered, whatever the rest are, so
neither reads further. A shape that changes (a hover that sets `d`, a Lottie morph) writes its program over
its old one when it fits in the room it was given (a quarter more than it took), so a tick uploads only that.
Corners are covered from the nearer of their two edges, so a pixel at a sharp corner can be off its exact area
by up to about a sixth, and edges of separate subpaths that coincide, facing each other, can leave a faint seam.

Covering a pixel from its edges costs the GPU two to three times what reading a mask does (4.5 ns a fragment
against 1.5 to 2 on an Intel Arc iGPU), so it's kept for where a mask falls short: a shape drawn through a
transform that magnifies it in any direction, or in perspective, whose mask's texels would show
(`edges::from_edges`). Drawn as it is, moved, turned or shrunk, as a page's icons, its svg images and its
animations mostly are, a shape comes from its mask (below), filtered bilinearly, a texel to a pixel at most. Both
renderers choose the same way from the transform alone, so a patched frame draws what a fresh one does.

A tile lists at most 64 edges, so a pixel reads at most that many. A shape not magnified, one whose tiles would
list more even at 4 pixels (dense hatching, hundreds of slivers in a few pixels) and a dashed stroke are drawn from a coverage mask
instead: curves flattened to a tenth of a device pixel, strokes outlined (miter, round and bevel joins; butt,
round and square caps; dashes, restarting on each subpath, up to eight lengths) before the transform so a
stretched stroke stretches as SVG's does, and the outline filled with the same signed-area rasterizer as glyphs.
The mask is cached by the path's content hash, the transform's linear part and a quarter-pixel offset, and the
GPU renderer draws it from the glyph atlas as one instance; moving it reuses its mask, and scaling or rotating
it rasterizes a new one. `currentColor` is the shape's CSS `color`, so a
hover rule recolors an icon with a paint-only patch, and so does one that sets `fill` or `stroke`. Each element's parsed attributes are kept, keyed by a hash
of the attributes, so a repaint doesn't parse again. This is the base Lottie animation builds on.

**Clip paths and reuse.** `clip-path` clips a box, or an svg element, to a shape. On a box, `inset()` and
`circle()` use rounded-rectangle clip records, as does `overflow: hidden`. `ellipse()`, `polygon()`,
`path()` and `url(#id)` are a `PushClipPath`: a few parts, each a path with its fill rule, combined in order
(union, subtract, intersect or difference, inverted or not, at an opacity), and a transform to the page. A part
made from a basic shape (an ellipse or circle, a rounded or plain rectangle, a polygon) keeps that shape too.
When every part has one (at most 8 parts, polygons of at most 16 edges, a transform that inverts), the clip is
exact: both renderers evaluate it per pixel. The GPU's clip record points at a small clip program in the stops
buffer (a header per part with its kind, fill rule, operation and opacity, then its points or its ellipse or
rounded rectangle and, under a rotation or skew, the matrix from the page to the shape), and the shader and the
CPU run the same math: a polygon's exact area per pixel after its points go to the screen, and an ellipse's or a
rounded rectangle's distance to its edge, antialiased the way rounded clips are. It needs no atlas page or upload
and stays sharp at any scale or pixel ratio; a patch that changes it rewrites the record and its program in
place. Any other part (`path()`, an svg `clipPath`'s children, a Lottie mask's path, a polygon of more edges) is
covered from its edges when the clip is drawn through a transform that magnifies it, or in perspective, by the
program a shape's fill is, made at the clip's scale: in the clip program, it
follows its part's header, padded to an eighth of its size's power of two, so a mask that changes a little keeps
its program's length and is written over in place. A clip of more parts, with a part too busy for its tiles, or
with such a part not magnified (where a mask is as sharp and cheaper), is a mask: the CPU rasterizes the parts into one coverage mask, cached by content like a shape's, and multiplies
it into everything inside; the GPU puts the same mask in the atlas, and a clip record that points at it, sampled
the way the CPU samples it. A `clipPath`'s shapes are in the user space of what it clips (a box's is its border box,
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
size of the region, so a patch can move what's in them. Glyph/path atlas growth is subject to configured budgets
and device limits; cache eviction and repacking can require additional uploads. Retention is not unbounded.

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
properties. The reader follows the Lottie Animation Community's Lottie Animation Format 1.0.1, whose JSON schema is
vendored in `conform/lottie/spec/` (Community Specification License 1.0, with its attribution). It's made of tables
(`lottie/spec.rs`): each object it reads lists the spec's object types it's made of, by schema name, with each
property they declare marked drawn, a label (names, counts) or warned, and the extensions it reads too (After
Effects' text layers, effects, expressions, the shape modifiers 1.0.1 leaves out, 3D keys), each labeled as one. A
key in neither, or an enumeration value the spec doesn't define, is named in a warning. A test walks the schema
and fails when one of its object types, properties or enumeration values isn't in the tables, or the tables name
one it doesn't have, and prints the coverage per section: every property of every 1.0.1 type is drawn, except
names, a group's property count and an unknown type's `ty`. The spec's defaults are drawn (round caps and joins,
a miter limit of 0, masks intersecting). Slots (`slots`, `sid`) give properties and image assets their values. A
file targeting another major version, or a newer minor one, is diagnosed. Where the spec's text and the players
all disagree, Sprig draws as the players do, and the difference is recorded: a stretched layer's time is
(t − st) / sr, not the t / sr − st its Precomposition Layer section writes, and its skew matrix, read literally,
is the transpose of the skew its text describes. Drawing a frame evaluates that model and emits `Path` commands with brushes, the same commands an
svg makes, so edge programs, gradients and masks are shared. Paths that aren't animated are built once at
load. Keyframes ease along their cubic Bézier (Newton's method, then bisection), hold, and follow motion paths by
arc length; layer transforms compose anchor, scale, skew, rotation and position, through parents, and a layer that
auto-orients (`ao`) turns along its motion path; precomps recurse with their own start, stretch and time remap,
clipped to their `w` and `h`. With no script engine, the expressions players meet most are
recognized by their text and run natively: `loopOut` and `loopIn` (cycle, ping-pong, offset, continue; on paths,
cycle and ping-pong), `wiggle` (smooth noise like ThorVG's, the same at the same frame), and `time` times a
number; others are diagnosed and their keyframes play. Each fill or stroke draws the shapes before it in its group
and the groups around it, in the paint's coordinates, so a group's transform carries a stroke's width with it.
Trim paths cut the flattened shapes, one at a time or as one, at device resolution. A repeater replaces the shapes
and paints before it in its group with its copies, as ThorVG makes them: copy `k` (counted on from the offset) is
moved by the repeater's position `k` times, scaled by its scale to the `k`th power and turned `k` times about its
anchor, and faded from the start opacity to the end; the first copy is on top unless later ones go above. Shapes
and paints after a repeater take all its copies as one. Shape modifiers remake the outline of each shape before
them in their group (and in the groups before them), in the shape's own coordinates and in order, as ThorVG does:
round corners cut each sharp vertex back along both sides, by up to the radius and half the side, and curve
through it, make a sharp rectangle a rounded one, and leave ellipses as they are; offset paths move each side out
(or in) and join them mitered, round or beveled, and grow an ellipse's radii; pucker and bloat pull the vertices
toward the center of the shape's points and push the control points away, or the reverse; zig-zags set ridges
along each segment, sharp or smooth. Merge paths make the shapes before them in their group one shape: merging
them as they are leaves the paths alone, and adding, subtracting, intersecting and excluding keep each shape, in
the group's coordinates, as a clip part (`ClipOp` union, subtract, intersect, difference, the first adding). A
fill after covers a merged shape as a rectangle around it clipped to its parts, so the boolean is exact at any
size on both renderers without cutting paths. Strokes, trims and modifiers after a merge follow each shape's own
outline, which waits for path booleans, and are diagnosed; so is twist. The document keeps a clock: `set_time`
marks the lottie elements whose frame moved, and the next update repaints their commands in place, the same patch
a hover makes (a frame that adds or drops a shape rebuilds the list). `is_animating` tells the host to keep
drawing, and `sprig view` advances the clock every frame while it's true. Each element plays by that clock on its
own (`Playing::playback`, a `lottie::Playback`): where it was at a moment, at a speed (negative plays backwards),
paused or not, through a stretch of frames or the whole timeline, looping or holding the end as its `loop`
attribute says. `Document::pause_lottie`, `play_lottie`, `seek_lottie`, `set_lottie_speed`, `play_lottie_segment`
and `play_lottie_marker` (a stretch the file's `markers` name) change it from the frame shown, which only repaints
when that frame moves; it lasts while the element plays an animation, through edits and a new file. C has the same
as `sprig_document_lottie_*`, and `sprig_document_load_animation` for a file the host read. Layer opacity
multiplies into colors, as on a single svg shape. An image layer is a `PushTransform` around a `Cmd::Image` of its
asset, faded by its tint's alpha: embedded as base64 in the file, or a file the document names beside the
animation (`Animation::image_files`) and loads with the page's images, `Document::set_image` handing it to the
animations that show it. A layer's masks are a `PushClipPath` around its commands: its mask paths in order, each
adding, subtracting, intersecting or differencing (lighten and darken are union and intersection), inverted or
not, at its opacity (an inverted mask's fades what's outside it, as the spec's Mask section has it; ThorVG
fades the hole), its outline expanded (or contracted) by a round-joined offset as ThorVG does. They start from
nothing when the first adds, and from the composition's frame otherwise; the frame also bounds an inverted mask.
When a mask is feathered (which ThorVG doesn't draw), the masks are a content mask instead: their clip around a
path filling the frame, blurred by half the largest feather as the layer is drawn, so the edge fades as After
Effects shows it; a feather larger across than down is diagnosed.
On the GPU, a tick that changes a mask rewrites its clip record in place and rebuilds the instances inside it, so
an animated mask doesn't upload the page again. A layer's effects run over what it draws, inside its masks, as one
`PushFilter` with a step each, in order, as ThorVG draws them: a Gaussian blur and a drop shadow, scaled as the
layer is drawn (blurriness to a deviation of 0.3 times it); a fill, a matrix to one color at its opacity; and a
tint, a matrix mapping luminance from black to white onto its two colors; and a tritone, a `Tritone` step mapping
each straight color's luminance onto its dark, midtone and bright colors (straight between them, the midtone at
half), mixed its blend of the way back. A tritone isn't linear, so on the GPU it's a pass of its own that
composites what came so far through the matrix so far and the tritone (`LAYER_TRITONE`). A stroke effect is a
content mask in place of the layer's masks: the masks it names, trimmed, stroked with a round brush, which also
recolors the layer when it isn't white. Other effects are diagnosed. A tick that changes only effect parameters
(a fill's color, a tint's amount, a blur's blurriness, a shadow's distance) rewrites them in place on the GPU: the
render core keeps, per filter, where its matrices, tritone colors, blur deviations and shadow offset were written
(`FilterLog`), and a patch writes the new values there when the passes still hold them (a blur no wider than its
target was sized for, a shadow inside its pass). When they don't, that filter is rebuilt with room to spare (twice
the reach and a few pixels more), so the ticks after patch again. A text layer's glyphs are `Path`s, one per glyph
(a stroke drawn over or under its fill, as the file says): the file's own glyph shapes when it carries them
(`chars`), and otherwise, set by `Animation::set_fonts` when the document loads the animation and again when it
gains fonts, outlines from the page's fonts, the font's family and style choosing the face (a family it doesn't
have is set in the default font, diagnosed). Either way the layout is ThorVG's: the document's size scales glyphs
made at size 100, tracking adds to each advance, lines break at `\r` and at spaces where the next word would leave
a text box, and each line is aligned to the start, middle or end of the box (justified lines are diagnosed and set
at the start); the box drops the first baseline by the font's ascent. In the page's fonts, each line of a
document is shaped as one run when the fonts are set, so it's kerned and its ligatures and marks join, each
cluster a path of its own (a cluster of one glyph shared by every document); right-to-left text is set left to
right and diagnosed. The file's own glyphs are set one character at a time, unkerned, as ThorVG sets them. The
document shown at a frame is the last that starts by then. Text animators (`lottie/animators.rs`, an extension
the spec leaves out) apply glyph by glyph, as ThorVG applies them to the file's glyphs (in the page's fonts too,
where ThorVG gives the whole text the first glyph's share): each range selector gives a glyph a share of
its change from where the glyph is counted (by bytes, bytes but spaces, words or lines; in percent of the text or
by index), through its shape (square with smoothness, ramps, triangle, round, smooth), eased and times its amount
(none without one, as in ThorVG). The shares move the glyph, scale and turn it about its origin (and an anchor the
alignment sets, by ThorVG's formula), fade it, mix its fill and stroke colors, set its stroke width, add tracking
from it on and line spacing to the lines after. Their anchor points, skews, 3D turns, hue, saturation and
brightness, randomized order, expression selectors and grouping by word or line are diagnosed, and so is text on
a path.

A track matte is a content mask: `PushMask { luminance, inverted }`, the matte layer's commands, `MaskContent`,
the matted layer's, and `PopMask`. Each half draws into a layer of its own, and the second is composited where
the first's alpha (or the luminance of its premultiplied color, CSS Masking's) says, or where it doesn't when
inverted. On the GPU both halves are passes the size of the clip they're in (the `<lottie>` box), not of what
they drew, so a tick that moves a shape inside a matte patches its instances like any other.

**Transforms.** A box with a `transform` wraps its commands (shadows to children) in `PushTransform` and
`PopTransform`. The matrix maps the box's coordinates to its parent's, about `transform-origin`, and renderers
compose the ones that nest. Both renderers evaluate every item in its own coordinates: each device pixel's center
is mapped back through the inverse to evaluate gradients, dashes, shadows and corner radii. This is not a
guarantee of exact pixel-area coverage under every transform. Edge
coverage comes from the signed distance in local units divided by how fast it changes across the device (the
length of the edge's normal through the inverse's transpose), so an edge is a device pixel soft at any scale,
turn or skew (exact for straight edges under any affine transform), and a transform that only moves keeps exact
area coverage. Dots of dotted borders and text drawn from distance fields use the transform's area scale (the
square root of its determinant) instead, exact for scales and turns. Glyph and path masks are filtered
bilinearly through the transform, as a browser's compositor does while it animates one. A clip records the
transform it was pushed under; an isolated opacity layer stays in page pixels. On the GPU each transform is a 64-byte
record (forward, inverse, scale) that instances and clips refer to by index, so changing a transform rewrites that
record and the ones nested in it, not the instances inside, unless a clip, layer or canvas inside it had bounds
worked out through it. Hit testing maps the pointer through each transform on the way down.

**Hit testing stays on the CPU,** from the laid-out boxes and a spatial index. When the pointer is over something
that's animating, the CPU evaluates that element's tracks at the event's time (see Animation). Hit testing does not wait for GPU
readback; capture and test paths can read pixels separately. Inside a line,
the pointer is over the innermost inline element whose glyphs it's on, so a link in a paragraph takes the hover,
the hand cursor and the click.

## Animation

Supported retained animation tracks avoid repeated style, layout and paint where their drawing can use those
tracks. Some values are evaluated in shaders; transforms and some filter/effect parameters need CPU work.
Transforms containing masks, clip paths or canvases can repaint at each tick, and Lottie evaluates and repaints
on the document side. Starting or ending a track can also invalidate paint.

**Tracks.** A transition or animation becomes one track per animated field: the field, the from and to values (or
keyframes), the start time, duration, easing, iteration count, direction and fill mode. Starting a transition writes
one track and points the record's field at it. GPU-evaluated fields need no CPU changes until it ends; transforms
and filter parameters that cannot be represented by a field track update retained records. `cubic-bezier()` and
the named easings are evaluated on the GPU by solving the curve with a fixed 20 halvings, the same steps as the CPU
evaluator, so the two agree to within rounding. A frame with only GPU-evaluated tracks writes the four-byte
clock and draws.

**Piecewise-linear easing.** Standard `linear()` works in timing longhands, both shorthands, keyframe-local
curves and custom effect input transitions. Number/percentage `calc()`, `min()`, `max()` and `clamp()` are
resolved once; length units are rejected. Canonicalization fills omitted positions, expands two-position
plateaus and clamps descending inputs. Duplicate positions make discontinuities; endpoints can extrapolate,
and outputs can overshoot. Immutable points are shared by styles/tracks. CPU and GPU use an upper-bound
binary search, with sixteen point pairs per existing 128-byte track-buffer slot on the GPU. Other easings
allocate no point records. Clock-only GPU fields still upload four bytes; no new binding, pass or instance
format is introduced, including in Lumina's pointer-based binding. Filter/shadow envelopes include easing
overshoot so retained layers keep the pixels that can become visible.

This follows [CSS Easing 2](https://drafts.csswg.org/css-easing-2/) and
[Web Animations fill phases](https://www.w3.org/TR/web-animations-1/#calculating-the-transformed-progress).
The current draft allows a single constant point and gives linear discontinuities a before flag. Captured
Chrome 158.0.8127.108 rejects a single point and uses the last coincident point even in the affected fill phases.
Its paused `steps(..., jump-start)` at exactly zero also retains the pre-jump value, while Sprig treats zero
elapsed time as active. [The reproducible oracle](fixtures/linear-easing-oracle.html) and
[captured values](fixtures/linear-easing-oracle.txt) keep those exceptions explicit; tests compare the remaining
syntax and sampled transforms. Sprig exposes resolved curves, not a CSSOM specified-value serialization API.

**What's built.** Transitions of `color`, `-webkit-text-fill-color`, `-webkit-text-stroke-color`, `background-color`, `border-color` (independent top/right/bottom/left longhands),
`opacity`, `transform`, `box-shadow`, `border-radius`, `filter`, `backdrop-filter` and `text-shadow` (see Transforms and Filters).
When a restyle changes one of those on an element whose `transition-property` covers it, the document
starts a track from the value before (or from where a running track is) to the new one, and paint ties it to the
commands that draw the value: the box's solid background fill, its border, its opacity (its fade, or its isolated layer), and the glyph runs
and decoration lines of its text and of descendants that inherit the color. `DisplayList` carries the tracks, the
ties and the time. The GPU keeps each track as a 128-byte record after the cold records (WebGPU guarantees four
storage buffers to a shader, and those are taken), and an instance names its track in the high 16 bits of its
kind, so even a bare glyph can follow one. For these properties, `Document::set_time` moves the clock with no restyle or paint, the host
hands it to `Renderer::set_time`, and that writes the clock and any CPU-evaluated parameter changes. While a track runs, paint keeps drawing what it ties
to, even at its transparent or fully opaque end: a box fading in from `opacity: 0` is painted and faded, and a
background going to `transparent` is still a fill. A track ends when its time is up, when the property changes
without a transition, when `transition-property` stops covering it, or when the element is no longer styled; the
element then repaints once with its style's value. Reversing a running transition to where it started shortens it
by how far it got (CSS's reversing shortening, from the eased progress), and a negative delay is shortened with it.

**Border colors.** Each side has its own clock, delay, easing, reversal and keyframe track. `border-color`,
`border` and side shorthands select the supported color longhands without expanding the timing lists: the
last matching entry, including `all`, supplies each side's timing as specified by
[CSS Transitions 1](https://www.w3.org/TR/css-transitions-1/#transition-property-property). Border widths/styles
remain non-animated. Important sides stay protected, including when keyframes use variable shorthands.
The CPU and GPU apply each track only to its selected side. Static sides retain their color; shader-only
clock ticks upload four bytes. Four simultaneously changing sides use four existing 128-byte track records;
static borders allocate none. No new pipeline, buffer binding or record size is needed. The important-property
mask uses one bit per animated longhand.

[Browser color samples and events](fixtures/border-colors-oracle.txt)
cover shorthand precedence, delays and zero-duration sides; CPU/GPU tests cover incremental changes, separate
keyframes and reversal.

**Discrete properties.** `-webkit-text-stroke-width` and `nav-up/right/down/left` support keyframes and
transitions. They switch at 50% of eased progress, with the same delays, direction, iteration, fill and pause
rules as other tracks. Following [CSS Transitions 2](https://drafts.csswg.org/css-transitions-2/#transition-behavior-property),
transitions require `transition-behavior: allow-discrete`; the default `normal` changes these values immediately.
The behavior list cycles against `transition-property`, and the `transition` shorthand resets it. The
timing and behavior of an already running transition remain fixed; removing its property cancels it. The
`-webkit-text-stroke` shorthand selects both width and color without shifting their timing-list position.
Allow-discrete also enables transitions between incompatible shadow/filter lists. This does not make other,
unsupported properties animatable.

On clock ticks, the document repaints discrete widths only when the sampled value changes, including
inheriting descendants and generated text. Explicit descendant widths form inheritance boundaries. No layout
is needed; changing glyph coverage can require new atlas entries and drawing commands. Focus routes are sampled
at the input clock, so an arrow pressed after the switch uses the new route even before the next paint update.
These tracks share timing data with renderer tracks but do not bind to shader fields.

**Corner radii.** Each of the four physical corner-radius longhands has its own clock, easing, delay, keyframes and
transition event name. `border-radius` selects all four without expanding timing-list positions. CPU drawing,
GPU fills/clips, host canvases and custom effects combine the sampled corners before joint overlap reduction,
then apply insets and sliced-fragment masks. This follows the [CSS overlap rule](https://www.w3.org/TR/css-backgrounds-3/#corner-overlap).
Reversing one corner leaves the others' clocks intact. A static-corner edit refreshes the shape without restarting
active corners. Important corners remain protected, including variable keyframes.

The existing linked command binding holds additional corner-track indices in reserved words. One reachable
radius binding evaluates the combined geometry; the other corner entries retain address slots but are skipped
by the linked chain. No new record stride, buffer or pipeline is required. When only shader-evaluated tracks
move, clock updates still upload four bytes. Static shapes have no radius bindings. Each independent active
corner has its own track record.
[Captured browser values and events](fixtures/corner-radii-oracle.txt) cover 40 sampled sets and 48 notifications;
retained/fresh CPU/GPU tests cover the resulting geometry, separate clocks, reversal and changing static corners.

Radii still use Sprig's circular-corner subset: one radius per corner, percentages resolved against width.
CSS elliptical pairs/slash syntax and separate height-relative percentage radii remain missing. The new browser
oracle uses pixel radii; inline percentage tests verify Sprig's retained/fresh consistency, not browser ellipse parity.
Radius tracks resolve percentages for each box or inline fragment. Images and background
tiles keep that box's rounded shape; a partial tile cuts only the edges inside it, so an edge shared with the
box is antialiased once. Nine-slice border images keep their own piece shapes, and SVG/Lottie drawing commands
keep their own geometry and viewport clips. An element's CSS overflow clip still follows its radius track.
Seam underlays keep the touching child's grown shape separate from the parent's border and padding corners.
The CPU and shader constrain that shape to the animated parent at draw time; a clock tick uploads four bytes.
Geometry edits refresh the binding, including changes to the child's size or radii, without restarting the
parent's animation. Host canvases and custom effects also receive the current content/border corner radii.

**Gradient/image animation (planned).** Moving stops alone is not a complete `background-image` interpolation
model. The [CSS Images 4 interpolation draft](https://drafts.csswg.org/css-images-4/#interpolating-gradients)
requires geometry and stop interpolation for compatible gradients, discrete switching for mixed length/percentage
stops, and cross-fades for different gradient functions or incompatible stop counts. Repeating gradients match
their repeated stop sequences. This is draft work, not a claim of browser interoperability.

Keep image values and their geometry until interpolation, then resolve them against each layer's tile or inline
fragment. Preserve keyword directions, radial size/center and unresolved lengths through retargeting and resize.
Lower compatible pairs to retained geometry/stop records; implement image cross-fades with premultiplied weighted
addition, not ordinary source-over blending. Verify omitted stops, hard stops, repeating patterns, multiple layers,
transparency, interruption and paused keyframes against independently constructed frames. Until these paths are
implemented, `background-image` remains outside the supported animation properties and requests are diagnosed.

**Text fill.** `-webkit-text-fill-color` sets HTML text's foreground independently of `color`. It is inherited,
with `currentColor` (the initial value) resolved against each element's own color. Generated content,
controls and ellipses use it too. Borders, decoration lines and text shadows keep their own color semantics;
SVG text continues to use SVG `fill`. Its transitions and keyframes use the existing GPU color tracks,
including transparency, importance and inherited animation overrides. Foreground runs and ellipses carry
exact command references, so equal-colored shadows cannot accidentally acquire a foreground animation.

**Text strokes.** `-webkit-text-stroke` sets `-webkit-text-stroke-width` and `-webkit-text-stroke-color`;
its omitted parts reset to zero and currentColor. Widths compute to nonnegative pixels before inheritance.
The `thin`, `medium` and `thick` keywords use 1, 3 and 5 forty-eighths of the element's font size; percentages
are invalid. Fill paints first, then the centered stroke, with miter joins and a miter limit of four.
Text shadows use the fill silhouette, including when the fill is transparent. Stroke color inherits its
own animation unless a descendant explicitly sets it, and currentColor follows that element's color.
The stroke has its own command binding, so fills, outlines, shadows and ellipses do not acquire each
other's animation. Color transitions and keyframes are implemented. Width animation is discrete, with
keyframes and opt-in discrete transitions as described above.

**Text shadows.** Each animated list entry retains a pass for its unblurred glyph masks, separable blur passes
when needed, and a tinted composite. The shader interpolates blur, offset and premultiplied color; clock-only
frames upload four bytes and keep the same glyphs and targets. Missing entries pad with transparent shadows.
Descendants follow the nearest inherited shadow track unless they set their own `text-shadow`; `inherit` and
`unset` continue following it. Ellipsis glyphs use the same tracks. Shadows keep coverage masks even at large
sizes and zero blur, so starting or finishing a blur does not change glyph representation. Static shadows keep
the pre-blurred glyph cache.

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

`transition_events` now reports Run, Start, End and Cancel with active elapsed seconds from retained property
tracks and registered effect parameters. Delays, interrupted/reversed tracks, removed targets and hidden
ancestors are covered. Full stylesheet replacements reconcile against the previous frame just like incremental
edits. Rust, C and the independent inspector history share this path; it builds no reader snapshots while
unsubscribed. Border colors and radii report individual longhand names, including when selected by shorthands. DOM bubbling/composite ordering and Web Animations objects remain absent; see
[transition contracts and browser evidence](transition-events.md).

Limits for now: a groove, ridge, inset or outset border changes color at once (its sides are shaded from the
color); a `currentColor` border or background doesn't follow a color transition; a background drawn on the
canvas (the root's or body's) changes at once. Instances can name up to
65535 tracks; past that, what they draw takes its end value at once.

**What can animate.** Currently `transform`, `opacity`, `color`, `-webkit-text-fill-color`,
`-webkit-text-stroke-color`, `background-color`, the four `border-*-color` longhands (also selected by
`border-color`/`border`), `box-shadow`, `text-shadow`, `filter`, `backdrop-filter` and `border-radius`.
Gradient/image interpolation remains planned as described above.
Layout properties also animate (below): `width`, `height`, `min-`/`max-width`/`height`, the insets, `margin-*`,
`padding-*`, `row-gap`, `column-gap`, `flex-basis`, `flex-grow` and `flex-shrink`, with their shorthands and logical
names, and `font-size` (below). `transition` or a keyframe on any other property (`letter-spacing`, …), or one not built yet,
is a warning naming what does transition, and the property changes at once.

**Layout properties.** A layout track is a track like the others (same clock, delays, easing, reversal shortening,
events and keyframes), but nothing draws it: the computed style keeps the end value, and before every layout the
document samples the running layout tracks at the clock into `Styles::layout_samples`, a sorted list of
(element, property, value) that the layout builder lays over the style when it converts a box (and that inline
margins and padding read for their edges). A frame built from scratch samples the same list, so a live frame is
the fresh frame at the same time. On a clock-only update, the elements whose samples changed (or whose track ended)
are laid out again in place, with their ancestors and siblings, and repainted; a frame with no running layout
track costs nothing extra. Values mix by kind: a length and a percentage mix as a linear `calc()` of a pixel part
and a fraction of the containing size, carried in the layout's own length handles (no interned `calc()` per
frame), so a percentage keeps following its container mid-flight; `em`, `rem` and viewport units resolve to pixels
when the value changes; `flex-grow`/`flex-shrink` mix as numbers. `auto`, `min-content`-style keywords, `none` and
`calc()` with `min()`/`max()`/`clamp()` over percentages switch at the halfway point, and transitions between such
a pair run only with `transition-behavior: allow-discrete`. Sizes, padding and gaps never go below zero during an
overshooting curve; insets and margins may. `font-size` and `letter-spacing` are not layout tracks: they inherit,
so a sample would have to restyle every descendant's text and `em` length each frame, which this path avoids.
`font-size` runs on the path of registered custom properties instead: its transitions and keyframes are tracks of
pixel sizes, sampled each update into `Styles::custom_samples` under the name `font-size`; the cascade puts the
sample in place of the element's own size (kept in `font_size_base`, which transitions head for) before anything
in `em` resolves, and the element and what inherits from it are restyled and laid out again. An animation doesn't
override `!important`; a transition does. `letter-spacing` doesn't animate.

**The CPU evaluator.** Tracks are deterministic, so the CPU can compute any animated value at any time without
asking the GPU. A clock-only animation does not restyle, lay out or repaint the page. The renderer still samples
transforms, filter matrices and host/effect inputs when those need CPU work; color and radius records can be
evaluated entirely by the shader. Other CPU evaluations include:

- **Retargeting:** a transition interrupted halfway starts its new track from the value at that moment.
- **Hit testing:** the boxes under the pointer are evaluated at the event's time.
- **Animation events:** the document reports keyframe start/iteration/end/cancel and transition
  run/start/end/cancel notifications when subscribed. These are frame logs, not DOM dispatch.
- **The CPU reference renderer:** `sprig render --time 0.3s` draws any moment of an animation, so an agent can
  check a transition frame by frame and GPU frames can be image-compared at fixed times.

**Bounds.** Culling and redraw regions use the area an element covers over the whole animation, not its current box.
Easing curves that overshoot (`cubic-bezier()` or `linear()`) widen that area; it is bounded from the curve's
control points and extrapolated endpoints.

## Benchmarks

**Idle scheduling.** The native host offers `Options::event_driven` (`sprig view --event-driven`) in both
threading models. It waits for input/system repaint when the document and inspector have no active animation
or timed interaction; the page/render pipeline stops sending empty frames. Continuous drawing remains the
default for game-style callbacks. `Options::repaint` accepts a cloneable, thread-safe `RepaintHandle` for
app-owned background changes and monotonic deadlines (`request`, `request_after`, `request_at`). The earliest
request wins; a notification wakes the existing event loop, whose timer schedules the frame without a timer
thread or recurring poll. The callback still runs on the document owner. Publish shared data before requesting
a frame; the handle does not transfer the document between threads. Future deadlines survive ordinary input
frames. Requests are queued before startup and rejected after shutdown; no request state is allocated when
the option is absent.
`run_app` has no file polling timer. Live-reloaded files are checked every 100 ms, without drawing an unchanged
page. The offscreen benchmark's idle case simulates host suppression and does not measure OS wakeups, power
or actual window-event-loop CPU consumption. Test those separately on cloud hosts.

**Native software windows.** Every native window has CPU rasterization and native pixel presentation through
softbuffer; `sprig-ui` feature `window-software` is a window with only that, no wgpu dependency or
initialization. `window` adds the GPU for `Options::renderer = Renderer::Auto`: try the GPU, then use software if
adapter, device or surface initialization returns an error, or the only adapter is a CPU standing in for one. Explicit `Software` bypasses GPU initialization; explicit `Gpu` reports its
failure. The CLI includes both and accepts `--renderer auto|gpu|software`. This is startup fallback; switching
an already running window after device loss remains unfinished.

Both renderers use the same input, focus, editing/IME, clipboard, reload, scroll and optional inspector paths,
with single-thread or window/page/render ownership. Event-driven scheduling sleeps when settled. The CPU
renderer retains raster caches and collects damage across queued deltas before presentation. Its
`set_view(size, origin)` bounds pixel storage to the visible viewport plus filter input padding. The inspector
has its own transparent CPU scene and is composited into the native buffer without altering retained page pixels.
GPU-only canvas commands and external textures without CPU reference pixels return explicit errors; provide
CPU content as images. Software presentation is opaque SDR RGB; it follows the platform compositor, without a
host-controlled swap interval. GPU atlas budgets do not configure CPU caches.

Correctness checks cover queued edits, scroll, reload, resize, DPI scale, unchanged repaint, inspector
close/reopen and native presentation on owner/render threads. Backend-selection tests inject adapter/device/
surface errors and verify that explicit software never calls the GPU initializer. The software-only dependency
graph excludes wgpu. CI is configured to run native tests on Windows and under Xvfb on Linux; the local native check is Windows.
Remaining completion gates are real hardware/driver failure coverage, device-loss recovery, platform IME and
occlusion integration checks, and cloud measurements of pixel generation, conversion/copy, presentation and
idle wakeups. Passing these correctness checks does not establish a performance result.

The separate [bench workspace](../bench/) compares Sprig markup and immediate mode with Dear ImGui and egui.
The completed-frame harness also includes Dear ImGui's maintained wgpu renderer and a separate pinned
[RmlUi 6.3 runner](../bench/rmlui/README.md), using RmlUi's supplied GL3 backend. It records 2x MSAA, FreeType,
hidden-backbuffer rendering and absent allocator instrumentation as differences. Linux CI compares llvmpipe
with the native CPU/wgpu workloads on the same runner; no new timing result is established by adding the harness.
A pinned [ThorVG 1.1.4 runner](../bench/thorvg/README.md) draws the same scenes, placed by hand, and 100 Lottie
spinners from the same file through ThorVG's CPU engine, as the comparison for Sprig's CPU renderer.
[The CI workflow](../.github/workflows/bench.yml) runs scenes on Ubuntu with lavapipe and publishes CPU frame
measurements, upload/allocation counters, a memory table and a JSON artifact. It does not currently collect GPU
timestamp durations or enforce a historical timing-regression threshold. The startup budget is reported, not
a timing-based CI failure gate. The [scene definitions](../bench/src/scenes.rs) are the current workload list.

The completed-render comparison includes native Sprig CPU rendering and actual
Sprig/egui/ImGui GPU rendering, with software-adapter and hardware runs labeled separately. Its initial workload set
is settled idle, forced redraw, hover, changing labels, virtualized scrolling and resize, at fixed viewports
and matched font/scale. See [the benchmark contract](../bench/README.md#completed-rendering-and-the-software-fallback)
for measurement boundaries, image validation and the unimplemented editing/IME, selection, menus, trees,
images, charts and startup scenarios. This harness does not yet establish a software performance result or
equivalence to WPF/wxWidgets. A native CPU-only run must not initialize a GPU device; GPU-driver emulation is a
separate comparison, not a prerequisite for Sprig's fallback. Presentation cost also needs host-level testing.

Cloud runs of coordinated, unpublished text changes can use the [source exporter](../bench/README.md#exporting-unpublished-sources-for-a-cloud-run).
It records Sprig/Glyphux commits, checks the local dependency overrides, replaces the machine-specific path
and hashes every exported source file. Keep that provenance with the runner/toolchain/adapter metadata and
results; neither a source bundle nor a local correctness check establishes a performance result.

Run timing and profiling on CI runners, never a developer machine. Local functional tests, image parity and
allocation-only `--smoke` checks are allowed. General superiority to another UI library is not established by the
architecture or a particular sample's draw/upload counters. GPU duration reporting and a statistically grounded
regression policy remain work to do.

## Live update

The window host watches source files and opens a **new document** when they change. It configures that document,
reports diagnostics and, if there are no errors, calls `Document::keep_state_from` before replacing the old one.
An error leaves the last error-free page visible. The new page restyles and lays out in full; the render mirror
and font/glyph state reset. This is not an incremental DOM diff.

[State transfer](../crates/sprig-document/src/keep.rs) matches by ID or by position under the nearest ID. It carries
scroll offsets, each user's focus and field selection, the focus domain, control values/checks/selections and
compatible typed host effect inputs. New markup wins when it changes a control's declared starting state.
Register effects on the new document before transferring their inputs. Arbitrary Rust objects, script state,
widget contexts and animation clocks are not preserved by this operation. Hosts using the C API can invoke
`sprig_document_keep_state_from`; they own file watching and application-state restoration.

## Scripting

There is no embedded JavaScript, TypeScript, Luau or WASM scripting runtime. `<script>` is recognized as planned
and diagnosed. Behavior currently comes from Rust callbacks and document mutations, `sprig-bind`, immediate
mode, retained widgets, or an engine using the C API. The host decides what activation and other events mean.

Agent tooling currently consists of the CLI and the playground's local HTTP API. A general socket/MCP mutation
protocol is not implemented. Adding one or an embedded language, with its state/lifetime contract, remains
a separate design decision.

## C API and front ends

The generated [C header](../crates/sprig-capi/include/sprig.h) remains usable from **C99** and C++; C23 is not a
requirement. Check `SPRIG_ABI_VERSION` against the linked library (currently 14). Breaking API changes are allowed
when needed; a version check does not make differently versioned headers and libraries interchangeable.

Both authoring paths exist: retained markup/tree APIs and the ImGui-style `SprigIm` callback builder. The latter
mounts in a document element, shares CSS, input, focus and rendering with markup, and offers controls, containers
and HTML islands through `sprig_ui_*`. Its borrowed `SprigUi` is valid only for the current synchronous callback;
do not re-enter document/core functions from that callback. Free the context before its document.

The C surface also exposes events, control state, fonts, IME, focus domains, custom effects and typed inputs,
host textures, render records/passes and the optional inspector. It is not full parity with every Rust API or
widget. Owned frame snapshots/deltas and shared custom/serial job pools are supported; see
[C API threading](#c-api-threading). The control table below describes Rust front ends, not a promise that each
entry has a C wrapper.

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

The table lists the Rust front ends, control by control. "im" is `sprig-im`, "widgets" is `sprig-widgets`; a dash
means no dedicated wrapper is built. Core markup may already provide the underlying control (for example,
`textarea`). The final column records remaining work, not a release schedule.

| Control | Sprig im | Sprig widgets | Next |
| --- | --- | --- | --- |
| Drag field (min, max, step, format) | `drag`, `drag_int` with `DragSpec`: Shift ×10, Alt ×0.1, click or Enter to type, Escape cancels | `drag`, `drag_int` |  |
| Vector fields, colored axes | `vec2`, `vec3`, `vec4` | `vec2`, `vec3`, `vec4` |  |
| Slider | `slider` | `slider` |  |
| Spin box (arrows) | `spin` with validated `SpinSpec`, f64 values, commit/cancel and keyboard stepping; C: `sprig_ui_spin` | `spin` bound to `Var<f64>`, including `ui!` | pointer-hold repetition, wheel stepping; [behavior](spin.md) |
| Checkbox, toggle, radio group | `checkbox`, `toggle`, `radio` | `checkbox`, `toggle`, `radio` |  |
| Combo, searchable | `combo` (search box past 9 items), `combo_enum`, `combo_with` | `combo`, `combo_enum`, `combo_with` |  |
| Color swatch and picker (HSV, alpha, hex) | `color`, `color3`: a chip and its hex code, opening a square of saturation and value, hue and opacity strips, the channels as drag fields and the hex code to type | `color`, `color3` | eyedropper, saved colors |
| Text input, placeholder, search box | `input_text`, `search` | `field`, `search` |  |
| Multiline text | `input_text_multiline` (C: `sprig_ui_input_text_multiline`) | `textarea`, including `ui!` |  |
| Collapsing header | `collapsing` | `collapse` |  |
| Tree view (selection, keys, lazy children) | `tree_view`, `tree_item`: arrows, Home, End; children built only while open | `tree_view`, `tree_item` | multi-selection |
| List box (single, multiple) | `list_box`, `list_box_multi`: a click, Ctrl and Shift clicks, arrows, Home and End (Shift extends) | `list_box`, `list_box_multi` | virtual rows for long lists |
| Table (resizable, sortable, virtual rows) | `table`: a heading's click sorts, its edge sizes its column, a press selects a row; only the rows in view built, and a cell holds any widgets | `table` with `TableVars`, on `VirtualList`: text cells, the rows shown in the order a compare function puts them | keys through rows; widgets' cells holding widgets |
| Tabs | `tabs` | `tabs` |  |
| Splitters | `split_h`, `split_v`, `pane` | `split_h`, `split_v`, `pane` |  |
| Docking | `dock` draws a `DockLayout` (stacks of tabs in splits, and floating windows over them): a tab dragged to a stack's middle joins it, to an edge splits it, along tabs goes between them, with a hint of where; panels keep their widgets' state when moved; the layout saves as a line of text | `dock` on a `Var<DockLayout>`: the same drags; each panel built once, moved with its panel, kept while it's closed; the frame built again only when the layout's shape changes | C: `sprig_ui_dock` on the layout's text in a `SprigString`, rewritten when the user changes it; floating windows in all three: a tab let go over its own panel's middle or off the dock floats, a window's bar moves it (kept in the dock) and its edges and corners size it, a let-go bar puts it on top, and an empty dock takes a panel back; per-panel options (closable, floatable, auto-hide to side tabs with flyouts, movable, reorderable, groups), a layout lock, and tab menus with close actions, app items and a close veto (C: `sprig_ui_dock_with`) | windows outside the app's window (OS windows) |
| Menu bar, menus, submenus | `menu_bar`, `menu`, `menu_item`, `menu_check`; arrows, Home/End, Enter, nested Escape, Tab exit, per-user label type-ahead | same shared navigation |  |
| Context menu | `context_menu`, Context Menu / Shift+F10 invocation, keyboard navigation and focus restoration | same |  |
| Toolbar, icon buttons | `toolbar`, `tool` with `icon` (inline SVG), `tool_separator` | `toolbar`, `tool` with `icon`, `tool_separator` |  |
| Status bar | `status_bar` | `status_bar` |  |
| Tooltip | `tooltip` (after half a second of hover) | `tooltip` | the core's `title` |
| Modal, popup | popups inside pickers and menus | — | next: modal |
| Toasts | — | — | next |
| Progress bar | `progress` | `progress` |  |
| Breadcrumbs | — | — | next |
| Property grid, inspector | `props`, `prop`, `prop_group`, `inspect` with the `Inspect` trait | `props`, `prop`, `prop_group` | widgets' `inspect`, reflection through `sprig-reflector` |
| Log, console | `log`: only the lines in view built, keeps to the end | `log`, the same | filter by level |
| Asset browser grid | — | — | later |
| Curve, gradient editor | — | — | later |
| Keyboard focus and navigation | Tab, arrows, Enter; trees, pickers and menus move their own focus | same | see [menu behavior and differences](menus.md) |
| Disabled, hover, active, focus states | theme rules for each, `:focus-visible` rings | same |  |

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

## Frame capture

Nobody should have to wonder why a frame took 10 ms. Every update records a fixed-size summary (stage times, the
paint path and the named `Fallback` that forced it, restyle causes by kind, what was relaid, repainted, scrolled,
how many commands changed) into a 240-frame ring kept in place, and the render core says how it took the list
(`RenderPath`, and a `RenderFallback` when it built again) for hosts to attach (`Document::note_render`). Fallbacks
are enums, not strings: each has a name, what it means and what avoids it, and nothing falls back without one.

A `FrameCapture` holds one frame by value: the baked display list (glyph outlines recorded, images by pixels) with
the element each command draws for as text, the frame history, and the render core's draws in backend order with
their pass, quad, fragments, clip chain and which clips trim them. It points into nothing live; element ids are
kept as bits, to find an element again if it still exists. It saves to a versioned binary of its own (`SPRIGCAP`,
version 1, no new dependencies), and a version it doesn't read is an error that says so.

Playback draws the capture's list on the CPU renderer with only the commands drawn by draw N kept (layers whose
composite is later left out), so the GPU's order is what's replayed; it reproduces the live frame pixel for pixel.
The pixel stack renders those prefixes culled to the pixel's neighborhood. Costs are estimates in plain fill
fragments (per-kind weights from the shader's work, plus clip tests, gradient stops and blur taps); findings are
checks over the capture alone, ranked with CPU findings by a fixed exchange rate. They read the core's own state so
they don't report what the engine already does: the capture's core marks plain clips, works out what opaque
rectangles hide, and is asked which layers it would keep on a next frame where nothing changes
(`RenderCore::passes_changed` after a clock step); those draws are left out at no cost. Real GPU time comes from
timestamp queries on a replay (`sprig capture --gpu-time`): each run also draws a fixed reference workload, and
times are read as ratios to it, since an integrated GPU's clock steps between runs (and with the CPU's load) far
more than any one draw costs. Parts are timed by taking their draws out, alternating with the whole run by run,
with differences inside the pairs' spread reported as within noise. Every kind is timed: each kind of
instance, and the commands that draw without instances of the paint pipeline (registered effects' shapes,
canvases, backdrops), so the kinds account for the frame.

## Agent tooling

- `sprig render page.html --size 800x600 -o page.png`: a deterministic PNG from the CPU reference renderer, and
  with `--time`, a chosen moment of the page's transitions.
- `sprig check page.html`: diagnostics as text or JSON, each with a file, line, column, and what to use instead.
- `sprig capture page.html`: what a frame cost and why (stage times, paint path and fallback reasons, findings
  as what to change, costliest draws), from a page or a saved `.sprigcap`; `--pixel X Y` and `--draw N` explain
  a pixel or a draw.
- `sprig dump page.html`: the node tree with computed styles and laid-out boxes, for checking layout without pixels.
- `sprig spec`: the supported subset as JSON, so an agent can look up a property before using it.
- `sprig playground`: a local page with an editor beside Sprig's drawing, for trying the subset by hand (its completions and hovers come from `sprig spec`, so it offers only what Sprig
  supports), with the browser's drawing of the same markup beside it to compare. The same page
  is published on GitHub Pages, drawing with `sprig-web` (built for `wasm32-unknown-unknown` with wasm-bindgen:
  one page kept between frames, drawn by the GPU renderer with WebGPU, or on the CPU where the browser has
  none; there `cpu::Renderer` keeps the last frame, its glyph and path masks and its layers, and draws again
  only where the commands an update changed were or now are), along with the conformance report. It runs in a
  dedicated worker that owns the canvas where the browser allows (see [Threads](#threads)).

## Milestones

These are implementation states, not promised releases or a fixed delivery order. The original M/G labels remain
here because diagnostics and earlier plans refer to them. The old typed-core table reused M1–M6 for unrelated
work; those entries now use descriptive names. Completing a row's base feature does not close the differences
in [Status](#status).

### Original milestone scope

| ID | State | Implemented and remaining scope |
|---|---|---|
| M0 | Implemented | Headless parse/style/layout/paint, CPU renderer and `render`, `check`, `dump`, `spec` tools. |
| M1 | Base implemented | Retained wgpu scene, incremental paths, window host, live reload and benchmark workspace. Some missing `background-*` properties still report this historical label; it is not a claim of complete paint support. |
| M2 | Partial | Input, hit testing, multi-user focus/navigation and readable event logs work. Embedded scripting and a general remote mutation protocol are not implemented. |
| M3 | Partial | CPU-culled scrolling, transitions, keyframes, animation/transition notifications, text entry and IME work. Compute culling, DOM event dispatch and Web Animations objects are not implemented. Remaining animation syntax may still report M3. |
| M4 | Partial | C API, native window host, browser renderer and engine samples exist. Production mobile/console hosts and complete engine adapters remain; sharing an engine's GPU requires its backend integration. |
| M5 | Superseded proposal | The original Speedline `<scene>` integration is no longer the target. Follow [Unified content and rendering direction](#unified-content-and-rendering-direction) and its delivery gates; useful animated/vector content belongs in the shared core. The element is still recognized but not executed. |
| M6 | Partial | Floats, inline boxes/spacing, vertical alignment, generated text, filters, backdrop filters and 3D transforms, `preserve-3d` scenes included, work within the limits below. An optional vello path was proposed, but is not implemented or a current dependency. |

### Unified content, HDR and emission roadmap

The [delivery sequence](#delivery-and-evidence) defines the new cross-cutting work: mixed native content,
optional HDR composition, an emissive light buffer and bloom, with disabled-path performance gates. Existing
Lottie/vector/host drawing is a starting point, not completion of that plan. HDR and emission remain planned.
This work joins G21's engine integration and the front-end work below; Speedline adoption is not a prerequisite.

### One core, equal front ends

The document already has public `create_element`/`create_text`, edit/template APIs and non-consuming event reads.
Markup is not the only way to construct it. Core nodes still use tag names, and components still describe markup
and child-index paths; the typed-front-end work is incomplete.

| Work | Current state / remaining work |
|---|---|
| Direct node creation (S1) | Implemented in Rust and exposed through C tree APIs. |
| Paint offsets (S2) | `set_offset`, `set_translate` and `Translate` are implemented. These do not constitute a general typed CSS transform setter. |
| Class handles (S3) | Implemented: document-scoped `ClassId`, registration/query/mutation in Rust and `SprigClass` in C. Invalid names, foreign handles and removed/non-element targets are rejected. |
| Transparent composition (S4) | Implemented; drawing can preserve the engine frame, with an optional backdrop. |
| Shared events (E1) | Implemented: readers use their own cursors instead of draining each other's events. |
| Restyle-root set (P1) | Implemented. |
| Element kinds | Planned typed primitive kinds rather than repeated tag-name classification. |
| Style handles | Planned public typed inline declaration blocks. Internal computed-style interning is not this API. |
| Typed geometry/effect updates | `set_effect_input` and its C equivalent are implemented. General typed plot-point updates remain. |
| Typed components | Planned named-part specifications; current `Component::parts` stores child-index paths. Shared behavior already exists in `sprig-components`. |
| C front ends | Markup/tree editing and immediate-mode building are implemented. Full Rust API/widget parity is not claimed. |
| Compile-time CSS | `css!` validates at compile time but emits text parsed again at runtime. Compiled rule construction remains planned. |
| Separate markup front end (L1) | Planned `sprig-markup` split, optional markup feature and front-end authoring guide. |
| Host-content primitive (L2) | Host canvases and engine-backed images work. A general typed host-content kind with intrinsic sizing and local-coordinate input remains. |
| General root model (L3) | Widgets can mount under an existing element, but default component construction still assumes/creates a body. Removing that assumption is separate work. |

Class handles are document-scoped and reject foreign use; register them again for a replacement page after
live reload. See [registered classes](classes.md). Planned style handles must follow the same lifetime rules.
Preserve `Document: Send`, exclusive ownership,
owner-thread restrictions for `Rc` front ends, and renderer handoff through resolved records/deltas. Every new
incremental path must match a fresh frame.

### Game UI milestones

| ID | State | Current scope and remaining gap |
|---|---|---|
| G1 | Implemented with differences | Absolute/fixed positioning and z-index contexts; stacking/outline differences remain below. |
| G2 | Implemented base C surface | Tree edits, templates, events, fonts, IME, field state and cursor; later additions include focus domains, immediate mode, effects and inspector. |
| G3 | Implemented | Shared WGSL/HLSL paint math, portable records and engine binding contract. |
| G4 | Implemented with limits | Filters and backdrop filters, including retained transitions/keyframes. Filter color clamping and backdrop-root differences remain below. |
| G5 | Implemented | Nine-slice URL and procedural gradient border images, sprite fragments and image tinting. |
| G6 | Implemented with control gaps | Checkbox, radio, range, drop-down/list select and textarea. Per-user label type-ahead and mouse/pen list range selection with edge autoscroll work. Native validation/input types and touch range-selection gestures remain. |
| G7 | Implemented subset | Markup bindings and translator hook; list expansion is one level and expressions are a small language, not JavaScript. |
| G8 | Implemented with limits | State-carrying reload and MSDF glyphs at large/scaled sizes. Selecting MSDF from an animated scale's maximum remains. |
| G9 | Implemented subset | Word breaking/wrapping, including textarea long words; `keep-all` still aliases `normal`. |
| G10–G12 | Implemented with differences | Inline boxes, vertical alignment and inline edge spacing; raised decoration placement and percentage inline spacing remain incomplete. |
| G13 | Implemented subset | Generated strings/`attr()`, quotation tokens and `<q>` with inherited, language-aware `quotes`. Supported paint properties animate on pseudo-elements. Scoped counters, reset/increment/set operations and reversed starts work. Native list markers and custom/predefined counter styles are integrated on main, with the dependency gate below. Image content and counter/content/quotes animation remain. |
| G14 | Implemented subset | Text around block floats; inline floats and inline boxes beside floats remain incomplete. |
| G15 | Implemented | Requested line heights, including below font metrics, with ink overflow/damage. |
| G16 | Implemented | CSS-wide resets, origin and layer rollback, user-origin sheets, importance, `all`, and named/anonymous/nested cascade layers. Static feature queries, viewport, color-scheme/reduced-motion, pointer/hover and resolution media queries work, and size container queries; other media features, style container queries and container-relative units remain gaps. |
| G17 | Implemented subset | Nested complex-selector lists in `:not()`, `:is()` and `:where()` work with descendant, child and sibling combinators. Filtered `:nth-child()` and `:nth-last-child()` accept complex `of S` lists. `:lang()` supports inherited extended language ranges and registry normalization. CSS nesting (`&`, relative selectors, nested `@media`/`@supports`/`@layer`) is flattened as sheets are read. `:has()` takes relative selector lists and restyles its anchors when what they find changes. Column combinators remain unsupported. |
| G18 | Partial | Shadow, radius, filter/backdrop-filter and generated-content animations work. Gradient/image interpolation remains. Layout animation/FLIP is still a proposal. |
| G19 | Done | 3D transform functions, `perspective`, `perspective-origin` and `backface-visibility` draw through a projection on the CPU and GPU, and hit testing follows it. `transform-style: preserve-3d` shares one 3D space: planes sorted back to front by a BSP tree, cut where they cross, each drawn directly through its projection, hit in the same order. No equal-cost-to-2D guarantee: a change inside a scene sorts and draws that scene again (a patch, the rest of the page untouched). |
| G20 | Partial | Text fill, centered text strokes with independent color/discrete-width animation, and animated local directional focus routes work. Escaped route IDs work; cross-document routing remains. |
| G21 | Partial | Engine-backed images and typed effect inputs work through C, wgpu and Lumina; Unreal draws registered effects and native RDG canvases. A reference D3D12 backend and Godot/Unreal texture hooks remain. Owned C frame handoffs, shared host job pools and serial execution are implemented. |

Near-term work is to finish the partial standards/engine paths and the typed-core work above, while fixing
existing correctness gaps. The inspector is implemented in the Rust host, C API, Godot, Unreal and Lumina samples;
remaining work includes motion dependency paths, inherited motion consumers, handler/dispatch tracing,
Rust widget call sites and richer diagnostic navigation.
Bindless follow-ups are in [Bindless Advantage](#bindless-advantage), and missing controls are in [Tool controls and flavors](#tool-controls-and-flavors).

Other open work includes seam coverage for adjacent independently antialiased shapes, more general paint-list
splices, counter-style padding and image symbols, grapheme-aware editing, accessibility
screen-reader integration, and mobile/console hosts. The [perf branch audit](perf-branch-audit.md) records which
experiments were integrated, discarded or kept for revalidation; an old experiment is not a shipped feature.

### Native list work under validation

Main includes native list-item counters and marker boxes, including inside/outside
placement, HTML numbering hints, the list-style shorthand and URL/gradient image markers. Captured text-marker geometry, including mixed-font inside markers,
now passes using per-run line heights and containing-block struts. External builds remain gated on publishing/selecting the Glyphux dependency; local validation uses its
unpublished changes. Preserved whitespace handling is integrated on main. Mixed-size text and inline objects beside floats now match seven
captured browser cases, using complete candidate-line metrics and shared float exclusions for placement. Nested
generated list-item markers now share counter/quote traversal, images, hit testing and Rust/C animation events.
Chrome 158 differs on generated list-item counter values; the captured oracle records that separately from matching geometry. Supported text paint transitions/keyframes now apply to markers,
with marker event targets, important priority and explicit inheritance boundaries. Image markers use the draft's 1em default and U+0020 separator, which differ from Chrome 158. Tall outside images do not enlarge the
principal line; the draft leaves that interaction undefined. See
[the list implementation status](lists.md). These additions remain local until the dependency gate is resolved;
the status below describes the checkout rather than claiming they are published.

The local checkout also supports anonymous string `symbols()` counter styles in list-style-type, list-style,
`counter()` and `counters()`. All five standard systems share one immutable alphabet and formatter, with
correct decimal fallback and marker suffixes. Representations are bounded to 256 Unicode code points,
including a negative sign, as allowed by Counter Styles Level 3; browsers may use a different limit.
Chrome capture covers 200 generated strings including signed limits, Unicode, escapes and empty symbols.
Named `@counter-style` rules now implement the five symbol systems plus additive and extends, with ranges,
fallback, negative signs, prefix and suffix. Origin/layer/source order selects whole definitions; media and
stylesheet changes refresh the shared registry and live generated text. Extends resolution and fallback walks
are iterative, including cyclic references; ranges normalize for binary lookup. A 4096-definition chain is
covered by tests. Of 590 captured strings, 586 match Chrome; four extreme empty-symbol cases differ because
Chrome falls back based on repetition count while Sprig emits the bounded empty result in constant work.
The 55 predefined names from the published Counter Styles Level 3 specification now use that same registry,
including Armenian, Georgian, Hebrew, CJK and Ethiopic numbering. Standard definitions and handles are shared
across ordinary pages; author definitions replace entries and refresh dependent aliases and fallbacks.
Directional disclosure markers follow horizontal LTR/RTL, including through `extends` and live changes.
The new browser capture checks 5,066 strings: 4,744 match Chrome exactly, while 322 record broader browser
ranges, square glyph choice and RTL disclosure string differences. A separate five-case capture documents
Chrome's pinned built-in aliases/fallbacks versus Sprig's live standard definition graph. No font geometry is
inferred from these strings. [Predefined counter styles](predefined-counters.md) lists ranges and evidence.
Padding requires shared grapheme segmentation; speech descriptors, image symbols, newer draft names and the
broader ready-made style collection remain missing. This is local work, subject to the same dependency gate above; see [counter styles](counters.md).

### Counters

`counter-reset`, `counter-increment` and `counter-set` operate on elements and generated boxes, in that order.
`counter()` reads the innermost instance; `counters()` joins nested instances. Names are case-sensitive.
Counter inheritance follows the published Lists Level 3 parent-first definition and captured Chrome behavior;
values propagate from descendant operations, while ancestor instances take precedence over same-name sibling
resets. Style containment creates local instances for descendant increments/sets while allowing outer reads.

The shared generated-content program tracks counter/quote participants and their ancestors. It caches strings
across unrelated updates and rebuilds order after structural changes. Reversed resets without an explicit
start use one discovery pass and one evaluation pass, rather than rescanning every counter subtree.
Integer tokens retain exact signed 32-bit values and clamp overflow; mathematical integer values round as CSS
requires. No runtime dependency is added. Live edits and worker cascades match fresh frames, and the C API
uses the same path. See [counters](counters.md) for supported styles, syntax and the remaining limits.

### Quotation marks

`<q>` has user-agent `open-quote`/`close-quote` pseudo-content. The inherited `quotes` property supports
explicit pairs, `none` and language-aware `auto`. All four quote-depth tokens work in document order, including
hidden subtrees, excess closes and style containment. These depth cases and German/Japanese/English marks
match captured Chrome 158.0.8127.108 generated text; containment excludes the scoping pseudo-element's own tokens. A sparse program tracks quoting owners and ancestors;
unrelated paint changes reuse cached strings. Structural changes rebuild order. Language, attributes, styles
and reparenting are checked against fresh frames; serial and worker cascades agree.
See [quotation marks](quotes.md) for language defaults, data provenance, examples and remaining limits.

### Localization

Typed translation requests are implemented in Rust bindings and the C API. `Model::translate` receives a key,
optional message attribute and unique named boolean/number/string arguments. `Some(text)` is displayed unchanged,
including empty strings and Unicode isolation marks; `None` displays `key` or `key.attribute`. The old positional
brace formatter has been removed. Markup uses `t(key, count: expr)`, `t_attr(key, attribute, count: expr)` or
key-only `data-t`. Arguments, dynamic keys/attributes and locale changes reactively refresh text and attributes.
`Model::locale_changed()` invalidates translation dependents at the next flush; normal document invalidation
handles layout. C hosts have the same scalar model and a synchronous output-writer callback; the document itself
remains independent of the page-thread binding model. C record/list registration is not exposed yet.

The app owns translation resources, locale negotiation, fallback between bundles and formatting-error reporting.
Fluent can supply the formatter without becoming a Sprig dependency. Its output is not parsed as markup or
passed through another placeholder formatter. Direct document text/attribute setters remain available for apps
that format elsewhere. See [localization](localization.md) for Rust/Fluent wiring and the executable C example.
Tests cover numeric plural selection in a host formatter, typed arguments, attributes, missing/empty results,
literal braces, locale switching, long text, isolation marks and incremental/fresh-frame equality. An end-to-end
Fluent resource test and resource-reload adapter remain optional integration work; the tests do not certify
Fluent's own formatting behavior.

Glyphux already supplies Unicode bidi analysis and visual reordering, including isolation characters in text.
Sprig passes the containing block's CSS `direction` (including inherited `dir="ltr|rtl"`) as the paragraph base.
Physical text alignment is resolved separately, and direction participates in shaping cache identity and worker
inputs. This follows [CSS Writing Modes paragraph direction](https://www.w3.org/TR/css-writing-modes-3/#direction).
CSS `unicode-bidi`, `dir="auto"`, bidi-aware ellipsis/editing, locale-aware casing and
grapheme-aware editing remain separate gaps. Translation lookup alone does not close these rendering and
input requirements.

## Status

The pipeline, front ends and features marked implemented above exist in the local tree. The latest local
conformance run at this snapshot has 6,800 fixtures: 6,490 pass, 8 are within a pixel, 302 fail and none crash.
Filtered-position syntax follows Selectors 4: `of` is ASCII-insensitive and its selector list excludes
pseudo-elements. Chrome 158.0.8127.108 differs in two captured queries: it rejects uppercase `OF` and accepts
`of ::before` as a nonmatching filter. These are explicit exceptions in the browser comparison tests.

Those fixture results do not measure the proportion of CSS implemented. The following are known limits and
differences, not a claim of complete browser compatibility. The
[compatibility audit](../conform/compatibility/audit.json) records these alongside the generated standard inventory.

### Layout, paint order and incremental updates

- **Paint order:** positioned boxes with no `z-index` are drawn in tree order among their holder's children, but
  with the child they're in rather than over all of the stacking context's in-flow content, so a later in-flow
  sibling of that child draws over them. Boxes lifted to a stacking context with the same `z-index` are ordered
  by when they were read (an out-of-flow one after the in-flow ones), not strictly by tree order.
- **Logical properties:** with no `writing-mode`, they map for horizontal text only. An inline-side declaration
  picks its physical side from the box's own `direction`, also for `inherit` (which copies the parent's value of
  that physical side). `revert-layer` and `revert` on a physical side don't reach a logical declaration of the same
  side in a lower layer or origin, or the other way round, and the inspector lists both as selected. An
  `!important` inline-side declaration protects both of its possible sides from animations.
- **Container queries:** an element is answered from the last layout, so a frame whose containers change answers
  lays out more than once (up to eight times); a page whose rules make containers keep changing each other's
  answers shows what the eighth layout made. `em` and `rem` in conditions use the initial font size rather than
  the container's. Container units are read from the same last layout: an element's style carries the size they're of,
  and once any sheet or `style` attribute uses them, a container that resizes styles everything in it again, used
  or not. Every box is horizontal, so `inline-size` is the width and `cqi`/`cqb` are `cqw`/`cqh`.
- **`:has()`:** an argument is matched by walking what it can find, with no cache shared between anchors: a
  `:has()` on an element with a large subtree (`body:has(.x)`) walks that subtree each time the element is
  matched. Telling which ancestors could be anchors uses their tag, ID and classes only, so an anchor written
  with attribute or state tests alone (`[open]:has(.x)`) is restyled on any change its arguments test below it.
- **Order:** `order` moves flex and grid items for layout only; they still paint, hit test and take focus in
  document order, where browsers paint them in `order`-modified order (focus follows the document in both).
- **Stacking:** a positioned box without z-index is above its in-flow siblings but not lifted out of its static
  ancestors. A z-index box stops at a clipping ancestor rather than joining the outer context with that clip.
  `set_offset` does not create a stacking context. An outline paints after its descendants, not last in the
  whole stacking context; inline outlines ring separate fragments.
- **Fallbacks:** style/structure edits can rebuild layout or paint. Rich text, changed command topology, complex
  clips/layers and content outside retained target bounds can miss patch paths. Ordinary scroll splices and
  children added to or taken out of other boxes are implemented on both document and GPU sides; supported splices
  upload appended/changed ranges rather than the full list. Runs holding clip paths and projections drawn
  directly splice too. A splice that adds or cuts a layer, mask, filter or canvas, or a projection drawn as a
  pass (or changes whether a kept one is), is a full upload, and so is one that moves a scroll container (content
  above it grew): its clip moves, and clips aren't patched. The clip programs splices append pile up in the stops
  until a build compacts them, as the instances they leave behind do.
  Dead instance storage is periodically compacted by a full build.
- **Floats:** left/right floats and clearing work, with text wrapping in narrowed line bands. Logical float sides,
  floats inside inline elements and inline boxes beside floats remain incomplete. Layout beside floats bypasses
  caches that do not encode the preceding floats.
- **Inline spacing:** start/end margin, border and padding consume line space, but percentage inline edges have
  no resolved basis. Raised text's backgrounds, borders and decorations remain on the original line baseline.
  `display: inline` is not a general browser inline formatting implementation for arbitrary element kinds.
- **Defaults:** fragments do not acquire a body or its margin. Images, SVG, Lottie and canvas default to block
  display; use inline display to put replaced content in text. Canvas defaults to 300×150 and uses CSS sizing,
  not HTML canvas width/height attributes.
- **Scrolling:** content is culled in 32-pixel CPU chunks. Most scrolls update transforms and thumbs; changed
  visibility can splice rows, while complex clips/layers/canvases can rebuild. Shrinking content clamps offsets
  at layout. `overflow: auto` uses the scroll-container path.
- **Scrollbars:** overlay content instead of reserving a classic scrollbar gutter. Standard/thin thumbs use
  8/4-pixel widths in 12/8-pixel lanes, with a minimum 24-pixel length. `scrollbar-gutter` and browser-specific
  scrollbar pseudo-elements are unsupported.
- **Virtual lists:** rows use one template height. Variable heights are unsupported; f32 offsets lose subpixel
  precision for content around 16 million pixels long. Virtualization bounds rendered rows, not all host data.

### Text, controls and focus

- **Text metrics:** small text uses unhinted coverage masks without browser gamma adjustment. Large text uses
  MSDFs; animated scale maxima do not yet select that representation. Paragraph origins snap to whole pixels,
  with glyph placement quantized more finely; SVG/Lottie drawing has separate placement behavior.
- **Whitespace and direction:** `pre-line` collapses spaces/tabs and preserves newlines, across inline runs.
  HTML source CR/CRLF normalizes to LF before entity decoding; a CR from `&#13;` or a text edit acts as a space.
  Preserved trailing spaces survive inline collection, including whitespace-only `pre` runs. Changing
  `white-space` rebuilds leaf topology when formerly collapsed text becomes visible. `pre` now includes
  preserved trailing spaces in line widths. `break-spaces` preserves their widths and adds breaks after each
  space or other space separator; min-content sizing uses those same opportunities, including for RTL text.
  Glyphux's per-span policy is carried through text caches and worker layout. Tabs still expand to eight
  spaces, so tab stops and breaks around actual tab characters remain incomplete. `pre-wrap` still hangs
  trailing whitespace unconditionally; forced-break conditional hanging remains work. Mixed inline wrapping
  suppression and full bidi whitespace trimming also need work. `word-break: keep-all` aliases `normal`. CSS direction sets the paragraph base and box/start-end alignment; Glyphux supplies Unicode bidi reordering.
  `unicode-bidi`, `dir="auto"`, direction-aware ellipsis/editing and vertical writing remain incomplete.
  Font-relative and viewport/container unit approximations are documented in [Properties](#properties).
- **Editing:** multiline wrapping, long-word breaking, selection, IME, password, checkbox/radio/range and select
  controls exist. Caret steps still need grapheme semantics, and specialized browser validation/input types
  are incomplete. Select/list and menu type-ahead search Unicode-lowercased labels with a one-second timeout; locale-specific
  collation, full case folding and Unicode normalization are not implemented. Mouse/pen list range drags support
  per-user anchors, modifier snapshots, live option edits, cancellation and clock-driven edge autoscroll.
  Selection changes use the shared Rust/C Edited event stream. Touch retains tap selection and scrolling.
  [List selection](input.md#selecting-list-box-ranges) records Sprig's gesture and event-timing policy.
- **Focus:** users have separate input/focus state. Directional route targets are revalidated when hidden or
  disabled; explicit focus-affecting attribute edits also check focus. Do not infer full browser focus lifecycle
  semantics for every style mutation. Shared domains arbitrate per-user ownership immediately; the losing
  document clears its local focus styling/editing/keyboard at its next update or input. Domains do not route keys.
- **Selection defaults:** the user-agent sheet favors application behavior: the page is non-selectable by default,
  with designated text elements selectable. This differs from browser page-wide selection defaults.
- **Case mapping:** `text-transform` uses per-character Unicode mappings without language-specific casing;
  capitalize uses whitespace word boundaries and uppercase rather than full titlecase rules.
- **Letter spacing:** applied after clusters, including a ligature as one cluster, without disabling ligatures.
  It contributes after the final character; ellipsis itself is not spaced.
- **Decorations:** `text-decoration-thickness` and its shorthand component support lengths, percentages, `auto`,
  `from-font` and draft width keywords. Explicit thickness and from-font metrics propagate from the declaring
  element; auto thickness and placement use the first decorated run. Geometry rounds to CSS pixels before device
  scaling; line-through uses an ascent estimate. Same-kind nested lines keep the innermost one. Thickness animation
  remains unsupported. See [text decoration contracts and browser differences](text-decorations.md). SVG text
  decorations are unsupported. Text shadows cover glyphs, not decoration lines, and paint beneath the text block.
- **Ellipsis:** only left-to-right line ends; uses the crossing glyph's font/style rather than the container's.
  Inline backgrounds can extend to the clip beyond the cut. Custom string ellipses are unsupported.
- **Text strokes:** fill then centered stroke, with independent colors and inherited computed width. Width
  animation switches discretely and repaints glyph coverage. SVG text uses separate SVG fill/stroke semantics.
- **Generated content:** strings, `attr()` and quotation tokens work, including `<q>` and `contain:style` quote scoping. Scoped counters work. List markers and custom/predefined counter styles are implemented locally, subject to the dependency gate above. Generated image content, draft `quotes:match-parent` and counter/content/quotes animation remain missing. Automatic marks use pinned CLDR 48 data and can differ from a browser's typography; see [quotation marks](quotes.md).

### Rendering, vectors and animation

- **Registered custom properties:** their transitions and animations cost a restyle of each animated element
  (and what inherits from it) every update they run, not a GPU track; nothing is restyled once they stop. A
  length and a percentage don't interpolate (they switch halfway, in transitions only with `allow-discrete`),
  where browsers mix them as `calc()`; animating one that a declaration reads inside a mixed-unit `calc()`
  makes a new interned `calc()` per frame. A registered value in relative units is made absolute after the
  element's own font size, so `font-size: var(--x)` with `--x: 2em` uses the parent's font size, where browsers
  find a cycle. Keyframe values substitute `var()` from the element's values without animations. Unregistered
  custom properties animate with keyframes (switching halfway) but transition only as custom effects' inputs,
  even with `allow-discrete`. `Document::register_property` replaces the host's earlier registration of a name
  rather than failing as `CSS.registerProperty()` does. `<image>`, `<url>`, `<string>` and transform syntaxes
  aren't supported.

- **HDR and emission:** the default renderer follows premultiplied sRGB conventions and contains 8-bit
  assumptions. End-to-end linear HDR composition, explicit emission above one, bloom and HDR display output
  are planned in [Optional HDR and emissive bloom](#optional-hdr-and-emissive-bloom); accepting a target format
  or an engine HDR window does not establish support. The SDR fast path must not pay for disabled features.
- **Opacity:** default fades multiply each draw's alpha. Overlapping children therefore differ from CSS group
  opacity; `isolation: isolate` requests grouped composition. Exhausting the layer budget falls back to plain
  fades, which changes overlap behavior. The default budget is 32 million texels, not unlimited layer storage.
  An inline element always fades per draw: `isolation: isolate` doesn't group it (`sprig check` says so), and
  its overlapping fragments, shadows and text show through one another. When opacity animates on more than one
  of an inline box's fading inline ancestors at once, or on the box itself too, the box follows only one track.
  Relative insets don't move inline elements, and filters, clip paths and masks aren't drawn on them (each a
  `sprig check` warning).
- **Colors:** every color is converted to sRGB as it's parsed, and colors outside sRGB are gamut mapped then,
  so wide-gamut displays show the mapped color. Transitions and animations interpolate in sRGB, where browsers
  interpolate colors written in `lab()`, `oklch()` and the other non-legacy forms in Oklab. `currentcolor` can't
  be the origin of a relative color or an input of `color-mix()` (the value is an `invalid-value` error).
- **Text fitting:** `text-fit` follows the CSS Text 5 draft: lines are broken at the text's own size, then each
  line's text is scaled about its start to fill the line (one factor for all lines with `consistent`, the
  smallest any takes). Inline boxes keep their size; letter and word spacing scale with the text (the draft
  scales only percentages of them). A line's height scales with its text when its line height comes from the
  font size (`normal`, or a number); a length line height is kept, the text centered in it as it was. Beside
  floats lines aren't fitted, and intrinsic sizes are the unfitted text's. A limit the draft would read as no
  limit (a grow under 100%, a shrink over 100%) is a warning, and the declaration is dropped. `box` in place of
  `consistent` is Sprig's own, not CSS's: the text is wrapped again at one size, the largest that fits the width
  and the content box's height (with no height of its own, the width alone), found by halving to within 0.2%.
  Inline boxes keep their size, and a text with inline boxes fits its width alone, as it's measured. `grow` never shrinks, so
  text too tall at its size stays so with `grow box`.
- **Line clamping:** `line-clamp` counts the lines of a block's own text, not those of blocks inside it, and
  the lines it cuts are dropped (as the standard property's `continue: discard`), the box as tall as the lines it
  keeps. An inline box on a cut line sits just below the text, hidden only where the block clips. Its ellipsis
  is always `…` (no `block-ellipsis` string). `display: -webkit-box` and `-webkit-box-orient`, which the prefixed
  property needed in browsers, aren't supported and are warnings: the clamp works on a block without them.
- **Individual transforms:** `translate`, `rotate` and `scale` animate as one transform with `transform`: a
  transition on any of the four starts for a change to any of them, and `!important` on one keeps animations off
  all four. Each interpolates as its functions would in `transform`.
- **3D transforms:** `transform-style: preserve-3d` keeps a box's children in one 3D space with it, sorted back
  to front and cut where they cross; the cuts aren't antialiased (pixels wholly in or out by their centers),
  while planes' own edges are. `overflow: clip` flattens a scene as other clipping overflow does, and
  `preserve-3d` alone doesn't make a box hold positioned descendants (its transform does). A change inside a scene, or to a plane's transform
  (an animation turning a cube), sorts and draws that scene again in a patch, the rest of the list untouched, so a
  scene changing every frame costs its own sort and draw a frame; a scene drawn inside a projected box that layers (see below) is drawn in that layer. A box seen in perspective draws directly through a projective transform record (see The GPU scene).
  One holding a filter, backdrop, clip path, canvas or effect instead draws into a layer at its flat place and
  is resampled bilinearly through the projection, so what lies outside the page before projecting is lost there.
  A transition or animation with a 3D end repaints its box every frame and patches its projection's record (one
  drawn into a layer rebuilds its GPU instances). Images in perspective sample the mip level for the box's
  own scale, not per pixel, so far, strongly foreshortened images can alias. 3D lists whose functions don't pair
  up, `matrix3d()` among them, aren't decomposed: they change at once instead of interpolating.
- **Filters:** consecutive compatible color/blur steps are combined and clamped once per run; browsers clamp
  between functions. Blur support is bounded to three sigmas and at most 512 pixels. Backdrop capture requires
  a copyable target and only sees the content already drawn there. Both filter properties support retained animation.
  GPU passes quantize to 8 bits while the CPU reference retains floats; nearly transparent filtered edges can
  have large straight-RGB readback differences even when their composited colors agree within rounding.
- **Backgrounds:** `background-repeat: space` supports whole copies and equal gaps, with one positioned copy when fewer
  than two fit. Standard physical positions support one/two values and
  four-value edge offsets; backgrounds also accept three-value offsets. Object positions, radial/conic centers
  and circle/ellipse centers share the standard parser. Relative offsets normalize to ordinary length math
  and resolve against each consumer's positioning area. Logical position keywords remain unsupported. An untiled gradient can extend
  into borders instead of repeating there. Very fine repeating gradients can use their average color.
  Repeating linear gradients without spaced tiles integrate a projected one-pixel box in premultiplied color;
  cardinal directions are exact, and rotated/skewed footprints use the inverse transform. The projected box
  approximates the full two-dimensional pixel footprint on diagonals. Whole repeats plus at most two partial
  intervals bound work by stop count; pixels contained in one ramp use its midpoint color. This adds no
  records, allocations or passes, and other paint kinds retain their existing evaluator. Radial/conic gradients,
  non-repeating hard stops and the separate spaced-tile sampler retain point-sampled color boundaries.
  The [static backdrop reproduction](fixtures/backdrop-hard-stop.html) now passes CPU/GPU comparison at
  1x, 1.5x and 2x; it previously differed along one column at 1.5x. This fixes sampling before backdrop blur,
  independently of filter interpolation. Rendering cost still needs cloud measurements.
- **Borders and seams:** bevel shades and dotted-border placement differ from browser choices. An opaque child's
  border seam underlay and nine-slice shared-edge handling exist, but arbitrary adjacent shapes can still reveal
  their independently antialiased edges. Outline `auto` is solid currentColor; `invert` is unsupported.
  Spaced border-image tiles use area coverage for gaps; fractional-edge filtering differs from Chrome's
  image sampling, although whole-tile placement follows the same rules. Procedural border sources retain
  fractional slice coordinates; Chrome's rasterized gradient slices can round them, changing repeat periods.
  Gradient `border-image-width:auto` uses the corresponding computed border width because gradients have no
  natural dimensions, following [CSS Backgrounds 3](https://www.w3.org/TR/css-backgrounds-3/#border-image-width).
  The checked Chrome build instead uses the resolved slice size; explicit widths avoid this difference.
  Spaced gradients weight the painted intervals inside the projected pixel footprint, using at most three
  centroid samples per axis independent of repeat count. This is exact for affine color ramps, but approximates
  nonlinear gradients and footprints crossing color stops; it is not full gradient supersampling.
- **Image files:** an animated GIF, WebP or PNG shows its first frame (an `animated-image` warning says so).
  Colors are taken as sRGB: embedded ICC profiles aren't applied, so a wide-gamut photo looks duller than in a
  color-managed browser. EXIF orientation is always applied, as `image-orientation: from-image`, the default,
  does; the property itself isn't supported. JPEG and lossy WebP pixels can differ from a browser's decoder by
  a few levels of rounding.
- **SVG files as images:** an `<img>` or `url()` naming an SVG file draws its shapes, built once at load as a
  standalone page and replayed at each place it's shown, so it stays sharp at any size and scale. One
  without a width and height of its own is 300 by 150 in an `img` (its `viewBox` fitted in that), fits the area
  as a background and fits 1em as a list marker, as CSS's default sizing says. Only `preserveAspectRatio` `none` or the default (`xMidYMid meet`) is honored; other alignments center. Fragment
  identifiers (`#id` views) are ignored, its text is drawn as outlines without text blur, and a border image
  doesn't use an SVG file yet (it draws the border's own style). What the file has that Sprig doesn't draw is an
  `svg-image` warning on the element or rule that names it.
- **Host drawing:** a transformed canvas receives a rectangular drawing region rather than an automatically
  rotated host viewport. The host supplies its own AA/depth behavior. Clips, masks and canvases can force a
  transform animation to repaint instead of taking the retained-transform path.
- **SVG:** focal radial gradients follow the SVG 1.1-style clamped focus and ignore `fr`. Clip reference-box
  keywords, nested clip-path clipping and non-shape uses inside clip paths are incomplete. Masks have one layer;
  file-image masks, mask positioning/repetition/compositing and mask-mode are not implemented. Gradient masks
  cover the border box. Path coverage masks (paths too busy to cover from their edges, dashed strokes, clips of
  more than 8 parts) are capped at 2048 pixels per dimension, so larger ones can be cut off even when the overall
  atlas can grow larger.
- **SVG text:** uses only the first x/y/dx/dy list values. Text paths, textLength, per-character rotation,
  decorations, text shadows and vertical writing are unsupported; some baseline positions are estimates.
  Patterns and markers are not implemented.
- **Lottie:** masks (feathered too) and alpha/luma mattes work, but effects other than blur, drop shadow, fill,
  tint, tritone and stroke, parts of text animators, text on a path, right-to-left text, expressions
  beyond loops, wiggle and time, 3D, blend modes, layer styles, strokes of merged paths and twist are incomplete
  and diagnosed. The reader covers every object type and property of Lottie 1.0.1 (a test measures it).
- **Animation:** the supported property families and fallback paths are listed in [Animation](#animation).
  Gradient/image interpolation remains missing. Layout properties animate by laying out again each frame they
  move; `font-size` animates by restyling the element and its descendants each frame it moves, and
  `letter-spacing` and other inherited text metrics don't animate. In `transition-property`,
  the inline-side logical names (`padding-inline-start`, `margin-inline-end`, `inset-inline-start`, …) select both
  the left and right longhands, since the side depends on each element's `direction`; browsers select one.
  `calc()` with `min()`/`max()`/`clamp()` over a percentage switches halfway rather than interpolating, and
  `interpolate-size` is not supported, so `auto` and the sizing keywords switch discretely.
  Some shaded borders, currentColor backgrounds/borders and root canvas backgrounds change immediately.
  `linear()` follows the current Easing 2 draft; constant curves and discontinuous fill boundaries differ
  from captured Chrome 158 behavior, as recorded in the animation oracle above.
  Instances can address at most 65,535 tracks; overflow takes the end value.

### Host and tooling boundaries

- **Native software presentation:** in every native window (alone through `window-software`), including the inspector,
  retained viewport drawing and startup GPU fallback. Runtime device-loss switching and broader platform
  integration validation remain open; [the completion gates](#benchmarks) distinguish these from offscreen
  and native presentation correctness. No native presentation performance result is claimed.
- **Reload** transfers selected state to a new document; it does not patch an existing DOM or preserve arbitrary
  host/script objects. The host re-registers effects and restores any extra application state.
- **Threading** is exclusive document ownership with optional worker jobs and separate render consumption.
  The page owner can also be the game thread; it performs substantial document work when needed. C callers
  can record owned, sequenced frame packets for a render-owned core, or synchronize direct core/document access.
- **Inspector** is removable and implemented for the window host, C API, Godot, Unreal and Lumina samples, and the web
  playground. It shows
  selected tree/style/box information, on-demand base cascade provenance and live motion with keyframe sources.
  Opt-in transition history preserves applied before/after declarations and interrupted endpoints. Inherited motion
  consumers, exact transformed picking outlines and GPU captures remain missing.
- **Unreal rendering** draws registered effects through the shared effect shader, including typed inputs and
  clock-driven geometry. Native GPU/CPU tests cover transformed/clipped/filtered effects, backdrop ordering,
  empty/growing ranges and fresh cores at two scales. Canvas `PassItem::Host` invokes an immutable native
  render-thread snapshot that adds RDG passes; parity tests cover composition and provider lifetime. Missing
  providers warn. Direct Slate presentation loads the existing SDR surface through its RDG custom-draw callback;
  transformed/stencil-clipped Slate widgets and HDR windows fall back to texture presentation. Engine texture
  registration remains separate work. Native tests cover offset/clipped RGBA8/BGRA8 surfaces and preserved host
  pixels; HDR output is not a tested native Sprig pipeline.
- **Touch adjustment** follows what browsers do for taps, which no standard specifies: a touch on nothing that
  takes taps presses the nearest tap target its contact covers. It's decided when the touch goes down, so the
  press, `:active` and drag events go to the adjusted target too, where a browser adjusts only the tap and
  long-press gestures and leaves `pointerdown` on the touched element. Its candidates are focusable elements,
  labels for checkboxes and radio buttons, open select options and `draggable` elements, not elements with
  script click handlers, which Sprig doesn't have. The C pointer event has no contact size, so C hosts get the
  default reach.
- **Diagnostics** report many missing features, but recognized/aliased syntax and the limitations above still
  need semantic audits. A clean diagnostic result is not proof of browser equivalence. Historical milestone
  fallbacks in the property parser also need refinement into feature-specific statuses.
- **Published reports** depend on the Pages workflow. Local inventory/report improvements do not update the live
  site until published. Layout fixture pass percentages measure those fixtures, not completeness of CSS.

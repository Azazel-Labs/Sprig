# Sprig in a foreign engine

How an engine with its own renderer draws Sprig, and what integrating it into one taught us. The worked example
is [examples/lumina](../examples/lumina): Lumina is C++23 on Vulkan, its shaders are Slang, and its RHI has no
vertex buffers or descriptor sets. Every draw gets one root pointer through a push constant, and every texture is
a slot in one bindless heap. That's the far end from wgpu, which Sprig's own backend uses. If Sprig fits Lumina,
it fits most engines.

## The shape of it

Sprig's C API (`sprig.h`) splits the work like this:

- **Sprig owns:** markup, style, layout, text, input, animation clocks, and the draw data: nine buffers of
  records, a mask atlas, an image atlas, the sizes of the layer targets, and the list of passes and their items.
- **The engine owns:** every GPU object. Each frame it copies the writes Sprig lists into its buffers and
  textures, then draws the passes with Sprig's paint shader, in its own render passes, between its own.

The Lumina host includes the demo's scene, input, the density query and a self-test against Sprig's CPU renderer.
Its backend uploads Sprig's buffers, manages targets and replays paint, effect and host-canvas draws.
Its shader is Sprig's own paint math, from the C API, with 80 lines of Slang that bind it. Until 0.71 it was
a 900-line hand port of the WGSL.

## The four steps, in an engine's terms

1. **Size.** Make each buffer at least `sprig_core_capacity` bytes. A grown buffer is written again whole, so the
   old one can be freed: in Lumina, `RHI::Retire` then `RHI::Malloc(GPUOnly)`. Make the atlas
   `sprig_core_atlas_size` square (R8 unorm) and the image atlas `sprig_core_image_atlas_size` square (RGBA8
   unorm). Clear a new atlas to zero: wgpu zero-fills new textures, but Vulkan, D3D12 and Metal don't.
2. **Copy.** Copy the buffer writes, the atlas writes and the image writes, then call `sprig_core_clear_writes`.
   With frames in flight, the GPU may still be reading last frame's records, so stage the bytes and copy them on
   the GPU timeline (Lumina: one transient block plus `CmdMemcpyBatch` and `CmdCopyMemoryToTexture`). Don't
   write into memory a frame in flight is drawing from.
3. **Targets.** Keep a texture of each `sprig_core_targets` size: RGBA8 unorm, sampled and renderable.
4. **Draw.** Draw the targets from last to first, then the root. In each, draw the passes whose `target` it is,
   from last to first (pass 0 is the root's only pass). Each drawn pass begins by opening the target, which
   clears it the first time, even when its only item is a canvas the host draws. Within a pass, draw its items
   in order.

A pass's globals are the 32 bytes at `globals_offset` in `SPRIG_BUFFER_GLOBALS`. In wgpu that's a dynamic offset.
In a pointer-based engine it's the buffer's address plus the offset. An instance draw is four vertices as a
triangle strip with `instanceCount = end - first` and `firstInstance = first`. Better, draw `SPRIG_RING_VERTICES`
(10) from `firstVertex = SPRIG_RING_FIRST_VERTEX` (4): the same pixels, but borders and box shadows are drawn as a
ring around their inside, which they leave untouched, so a big panel's border or shadow doesn't shade the whole
panel. The shader indexes records by
instance index, so the engine's instance index has to include `firstInstance`: `SV_VulkanInstanceID` in Slang,
`instance_index` in WGSL, `[[instance_id]]` plus base instance in Metal. D3D12's `SV_InstanceID` doesn't
include it, so pass `first` in a root constant there.

## The shader

Each of Sprig's two shaders (paint and effects) is its math and its bindings. The math reads every record
through a function it declares and leaves undefined:

| Accessor | Reads |
|---|---|
| `sprig_globals()` | the pass's `SprigGlobals`, 32 bytes at `globals_offset` in `SPRIG_BUFFER_GLOBALS` |
| `sprig_clip(i)`, `sprig_stop(i)`, `sprig_xform(i)`, `sprig_cold(i)` | record `i` of the clip, stop, transform and cold buffers |
| `sprig_atlas(p)`, `sprig_image(p, source)` | texel `p` of the mask atlas (its red) and of the selected image texture; uniform bindings ignore `source` |
| `sprig_layer(p, source)`, `sprig_mask_layer(p)` | texel `p` of the selected layer and per-draw mask textures; uniform bindings ignore `source` |

The math is entered through `sprig_vertex(vertex, instance)` and `sprig_fragment(varyings)`. The bindings define
the accessors in the engine's binding model, and add two entry points that build an `Instance` and call the math.
For optional mixed-image batching, resolve `sprig_core_image_sources` into a backend-owned table indexed by
global instance index, use `sprig_core_pass_items_batched`, and write the selected image slot to the reserved
flat `Varyings.tail.z` after the vertex math. External IMAGE instances select their host texture; other IMAGE
instances and FIELD glyphs select the atlas. Enable the device's non-uniform sampled-image feature and annotate
descriptor accesses accordingly. Keep the ordinary getter and a uniform shader variant as the fallback.
For images plus unmasked composites, use `sprig_core_pass_items_bindless` and resolve
`sprig_core_texture_sources` instead. An entry with `pass == SPRIG_NO_PASS` supplies an opaque image key;
otherwise resolve that pass's `target`, including late backdrop passes. LAYER, BLUR and HOST instances select
that primary texture in `tail.z`. MASKED keeps the draw's layer slot and separate mask binding; FIELD always
uses the image atlas. Annotate the layer accessor's non-uniform access too. Only contiguous global instance
ranges merge; masks, host callbacks, effects, backdrop copies and pass boundaries preserve their positions.
Preparing a late pass's selector does not permit drawing that pass early.
All three pass-item getters share scratch storage; copy an outer list before reading a nested backdrop's list.
ABI 8 changes the layer accessor to take `source`; rebuild headers, shared shader math and backend wrappers
together. Uniform backends ignore the new argument. GPU records, the paint root and sampling math are unchanged.
ABI 9 additionally encodes independent border-color sides in existing track-header bits. Rebuild
with the matching generated header and shared shader; record strides and the paint root remain unchanged.
ABI 10 also uses radius-binding reserved words for independent corner-track references. Follow
linked binding indices; skipped slots are not additional draws. Rebuild the C library and shader together.
ABI 11 adds transform records seen in perspective (`t[3]` is 2, see `SprigXform`): they hold a
projective inverse, the vertex stage outputs homogeneous positions for their instances (`w` may be other than 1;
keep the hardware's near clipping, and don't cull back faces), and the fragment stage takes each pixel back
through the inverse. Strides are unchanged. A backend that ports part of the shader must port this too, or
draw the pages it shows without 3D transforms in perspective.
The current ABI 12 bakes fill gradients' colors into ramps after their stops (`SPRIG_GRADIENT_RAMP` in
`aux1[0]`). Upload the stops buffer as the core writes it; buffer sizes and bindings are unchanged.
ABI 16 adds `SPRIG_LAYER_TRITONE`, a layer composite through a tritone (Lottie's tritone effect) whose cold
record follows its matrix's; port it with the rest of the composite, as the C example does.
ABI 17 replaces `SprigTextInput`'s `kind` (and the `SPRIG_FIELD_*` numbers) with `hints`, a `SprigInputHints`:
the field's keyboard mode, Enter key, capitalizing and correcting. The render contract is unchanged.
Lumina retains immutable selector allocations across invocations. It compares the complete resolved table,
including its length, and allocates a replacement when instance placement, target allocation or resolved slots change. Old
allocations retire after queued readers finish; borrowed texture slots must obey the same lifetime contract.
See [Bindless Advantage](design.md#bindless-advantage) and the Lumina example for costs and lifetime rules.
The C API hands over both parts:

- `sprig_shader_hlsl()` is the math as HLSL. naga translates it from the WGSL that the wgpu renderer runs, so the
  two can't drift. `sprig-capi-gen` writes it as `crates/sprig-capi/shaders/sprig_paint.hlsl`, and CI checks it
  with dxc (HLSL 2018 and 2021). It compiles with Slang too.
- `sprig_shader_hlsl_bindings()` binds the math as wgpu does: one register per buffer and texture. It's a
  starting point. Lumina's bindings ([SprigPaint.slang](../examples/lumina/Source/SprigPaint.slang)) fetch
  records through device addresses and a bindless heap instead, in about 80 lines.
- `sprig_shader_wgsl()` is the WGSL whole, with wgpu's bindings, and `sprig_shader_wgsl_core()` is its math alone.
- `sprig_fx_shader_*` are the same four for the effect shader.

The vertex math gives clip space with +y up, as Direct3D, Metal and wgpu take it. Vulkan's has +y down, so
negate y in the entry point (the reference bindings do when `SPRIG_CLIP_Y_DOWN` is defined), or flip the
viewport.

## Building and reading the page

### C API coverage

| Area | Available to C and C++ |
|---|---|
| Markup | HTML/CSS loading, named style sheets, diagnostics, live-reload state transfer, images and fonts |
| Tree and values | Create, insert, clone, template, move and remove nodes; traverse; read attributes/text; edit live field values |
| Reactive markup | `SprigModel`: scalar values, text/attribute/class/field bindings, two-way events, typed named translation arguments and locale invalidation |
| Interaction | Pointer, wheel, key, gamepad, IME, focus domains, control state, event and animation logs, hit tests and scrolling |
| Immediate mode | `SprigIm` and scoped `SprigUi` callbacks: text, buttons, checkboxes, radio/toggle, sliders, text/search fields, numeric/vector/color fields, lists, tables, logs, menus, trees, layouts and markup islands |
| Rendering | Incremental core uploads and passes, CPU images, shaders and host canvases, including rounded-layer compositing |
| Effects | Register custom C/C++ callbacks with typed CSS inputs; emit antialiased shapes with gradients, dashes and glow; register built-in lightning |

Both front ends share one document, CSS, input and renderer. No Dear ImGui dependency is needed. Rust's typed
`Inspect` helpers, declarative widget macros and data-binding closures are not C abstractions; C hosts use
explicit widgets, scalar markup models, node edits and event handling. Custom effects can be authored in either language.

### Immediate mode from C

Create a dedicated markup element for the immediate UI, then mount it with `sprig_im_new(doc, root)`.
Mounting takes over that element's children; the rest of the markup is preserved. A zero root takes over
the body's children. `sprig_document_set_theme` installs the shared component theme and a named flavor.

```c
static void controls(SprigUi *ui, void *data) {
    bool *enabled = (bool *)data;
    SprigStr label = { "Enabled", SPRIG_NUL };
    sprig_ui_checkbox(ui, label, enabled);
}

/* Once: im = sprig_im_new(doc, sprig_document_element(doc, "tools", SPRIG_NUL)); */
/* Each frame: send input first, build, then update the document and render core. */
sprig_im_frame(im, doc, controls, &enabled);
sprig_document_update(doc, width, height, scale);
sprig_core_update(core, doc);
```

Container functions (`sprig_ui_panel`, `window`, `row`, `grid`, `menu`, `split_h`, etc.) invoke nested callbacks
synchronously. A builder is valid only in the callback receiving it. Inside callbacks use `sprig_ui_*`;
do not re-enter document/context/core functions on the borrowed page, retain the builder, throw an exception,
or longjmp across Rust. Values and strings are borrowed only for each call. Text fields take `SprigString`,
a growable UTF-8 buffer owned by the host, so typing cannot overflow or truncate a fixed C buffer.

`SPRIG_UI_SITE(ui);` before a widget tells the inspector which line of C built it (`__FILE__`, `__LINE__`,
`__func__`); C++20 can pass `sprig_site()` for the column too. When the developer clicks that line in the
inspector, `sprig_document_inspector_take_source` returns its file, line and column after the next update, for
the engine to open in their editor. See [the inspector](inspector.md#where-code-built-a-widget).

Widget responses carry their node and clicked/changed/hovered/held/submitted flags. Labels support `##` and
`###` IDs; `sprig_ui_id` and `scope` identify changing/reordered content. Unchanged frames make no document
edits; omitted widgets disappear. `sprig_im_problems` reports duplicate IDs. A failed widget stops further
widget work in that frame and `sprig_im_frame` returns the failure. Edits already made remain; rebuild on the
next frame. A panic poisons both context and document. Recreate the context after replacing its document or
removing its root; a context is deliberately tied to the original document.

[`examples/c/immediate.c`](../examples/c/immediate.c) is an executable mixed markup/immediate-mode example,
compiled and run in C99 and C23 modes with gcc and clang in CI (older compilers spell C23 `c2x`), and
syntax-checked as C++11. The public header remains usable by all three. The
[Lumina demo](../examples/lumina/README.md) uses the same API to control host triangle AA alongside markup.

### Reactive markup and localization from C

`sprig_model_new(doc)` creates a model on the page thread. Register boolean, f64 or UTF-8 values with
`sprig_model_set`, optionally install `sprig_model_set_translator`, then bind a subtree once using
`sprig_model_bind`. Set values or call `sprig_model_locale_changed`, flush, then update the document.
For two-way fields, enable the event log and call `sprig_model_take_events` after input and before flush/update.
The callback receives typed named arguments and writes opaque UTF-8 output; missing and empty messages differ.
See [localization](localization.md) and [the C example](../examples/c/localization.c). Models stay on their owning
thread and reject a different document. Recreate/rebind for replacement markup or a reloaded document.
C record/list registration is not exposed. Direct node setters remain available without a model.

### Retained markup from C

A C host isn't limited to markup. `sprig_document_create_element`, `sprig_document_create_text`,
`sprig_document_insert_html`, `sprig_document_move` and `sprig_document_remove` build and change the tree;
`sprig_document_template` and `sprig_document_insert_template` copy a parsed element in with no parsing, for
lists. `sprig_document_parent`, `first_child`, `next_sibling` and `tag` walk it. A `SprigNode` is a 64-bit
handle: it stays its node's while the node is in the page, and a removed node's handle fails with
`SPRIG_ERROR_RANGE`, even after its slot is reused.

Turn on the event log (`sprig_document_set_event_log`) to read what input did once a frame, with
`sprig_document_event_count` and `sprig_document_event`, instead of acting on each `SprigResponse`;
`sprig_document_animation_event` gives where keyframe animations got to. For typing, `sprig_document_text_input`
says which field is being edited, where its caret is and what keyboard it wants (for a system keyboard or an
input method's candidate window; `sprig_document_input_hints` gives any player's, and docs/guide.md maps the
modes to Steam, Xbox, iOS and Android keyboard types), `sprig_document_compose` shows an input method's
composition, and `sprig_document_commit_text` takes a console's text prompt. `sprig_document_add_font` adds a face from memory, and `sprig_document_cursor` names the
mouse pointer to show.

To see where a frame's time goes, `sprig_document_set_update_timing` has each update time its stages, and
`sprig_document_update_timings` fills a `SprigUpdateTimings` with the last one's style, animate, layout, paint and
other nanoseconds. They all run on the thread that calls `sprig_document_update`; what the renderer does after, the
host times itself. It's always built in and off until turned on.

To see why, capture a frame: `sprig_document_capture_next_frame` has the next update record what it touched, and
`sprig_document_save_frame_capture(doc, path, len)` after it writes the frame to a `.sprigcap` file, by value (its
list, the elements it draws for, what the update did and why, every draw in order). `sprig capture frame.sprigcap`
prints what it cost and the findings, and replays it draw by draw; see [inspection](inspector.md#why-a-frame-cost-what-it-did).

### Custom effects from C and C++

`sprig_document_register_effect` registers a name, typed parameters, a reach callback and a paint callback.
An element styled `effect: orbit` invokes the effect registered as `orbit`; a parameter called `speed` reads
`--orbit-speed`. Number, CSS length and color inputs support cascading and transitions, with defaults copied
from registration. Inputs arrive in registration order. Colors are straight-alpha RGBA8, red in the low byte.

Hosts can set inputs directly with `sprig_document_set_effect_input(doc, node, effect, param, kind, value)`.
Kinds must match registration; lengths are CSS pixels and nonfinite numbers fail without changing the input.
An override is local to the element, takes precedence over CSS and its transition, and repaints without
restyling or layout. `sprig_document_clear_effect_input` restores the current CSS input, including a running
transition. Rust uses `Document::set_effect_input` with `Value` or `None`. No-op writes do no work. Replacing
or removing a registration clears its overrides; live reload carries compatible inputs to matching elements.

The reach callback declares how far beyond the element's border box the effect may draw, including glow.
The paint callback receives the box, corner radii, time, stable element seed and resolved inputs. It emits
lines, tapered polylines, discs, rings, arcs, pies and rounded rectangles through `sprig_fx_*`. Those shapes
use Sprig's shared CPU/GPU math, with analytic AA, optional feather, gradients, dashes, glow and additive light.
Coordinates are page CSS pixels: add the frame's rectangle origin to local coordinates. The render core
handles target scale, placement, clipping and layers. `sprig_document_register_lightning` also exposes Sprig's
built-in lightning, configured through its CSS parameters.

Callbacks must be deterministic and safe to call concurrently from any thread. They may run more than once
per displayed frame, including CPU rendering. Paint may call `sprig_fx_*`; callbacks must not re-enter a
document or core, retain borrowed frame/builder/input pointers, throw C++ exceptions or longjmp through Rust.
A failed shape, failed paint callback or invalid reach poisons the invoking handle with `SPRIG_ERROR_PANIC`.

Registration copies parameter names/defaults and takes ownership of host data on success. Its optional release
callback runs once after the last referencing document or frame lets go, possibly on another thread.
Replacing or unregistering an effect does not invalidate old frames. `sprig_document_keep_state_from` shares
registrations into the replacement page; it replaces any registrations already there. Without a release
callback, keep host data alive until all referencing documents and cores have been freed.

[`examples/c/effects.c`](../examples/c/effects.c) is a standalone C99 example tested in CI.
[`CustomEffect.h`](../examples/lumina/Source/CustomEffect.h) is the Lumina demo's C++ effect, exercising all the
shape functions, typed CSS parameters, animation and a filtered opacity layer.

For CPU thumbnails or comparisons involving additive light, use `sprig_document_render_cpu_over` with an
opaque background. It composes the background before drawing; exporting onto transparent straight-alpha
RGBA8 first loses light brighter than alpha, which cannot be recovered by compositing that image later.

Lumina compiles `sprig_fx_shader_hlsl()` with [`SprigFx.slang`](../examples/lumina/Source/SprigFx.slang).
For each `SPRIG_ITEM_EFFECT`, it reads `sprig_core_effect_place`, binds the effect records and that placement's
uniform offset, sets its scissor, then draws six vertices per instance as a triangle list. It restores the
paint pipeline and pass scissor afterwards. The self-test requires root and layered effect draws and compares
their pixels with the CPU renderer. CSS filters use the paint pipeline; they are separate from registered effects.

[Unreal's Rust adapter](../examples/unreal/README.md#custom-effects) also draws registered effects through the
shared generated shader. Its sample registers an `Effect` implementation for each page, with typed CSS/host
inputs. Draw records and placements are copied into the render-thread frame; the render graph keeps effects in
painter order with paint, layer composition and backdrop capture. Host canvas callbacks and engine image
registration are still separate unfinished paths.

### Engine textures as images

`sprig_document_set_image_texture` associates an image address with a nonzero 64-bit host key and dimensions.
Markup can use it in `<img src="engine://preview">`, backgrounds, sprite fragments and nine-slice borders.
The render core emits `SPRIG_ITEM_IMAGE` with that key and an instance range. Bind the named texture as the
image texture (`sprig_image_texel`, group 0 binding 6 in wgpu), draw the range, then restore the image atlas.
All existing image sampling, tinting, clipping, transforms and layer composition still apply.

The host owns the texture and synchronizes writes before Sprig samples it. Supply a single-sample 2D texture
of the declared size, premultiplied sRGB-encoded colors through a non-sRGB view; resolve MSAA first. Do not
sample the current render target. Contents can change each frame without a document update, atlas copy or
GPU readback. Resize by replacing the image source and backend binding together. Missing keys must produce
a backend diagnostic. Optional RGBA8 reference pixels support CPU rendering; otherwise CPU output is
transparent. External images sample mip zero on both paths. Changes to an external image command and
structural splices involving external images rebuild GPU draw data; transform-only patches still work.

Rust constructs `Image::external` or adds a key to a CPU reference with `Image::with_texture`. wgpu's
`Renderer::set_texture` binds the key and retains the texture handle; removing a binding restores the CPU
reference. Lumina uses a key-to-bindless-slot map and demonstrates an animated render target inside markup.
For a wgpu resize, register the new texture under a new key, replace the image source with that key and size,
prepare the updated document, then remove the old binding. This keeps in-flight frames on their old texture.
The Godot and Unreal adapters do not expose this registration yet; their ordinary image paths are unchanged.
The C pass item is now 32 bytes and includes `uint64_t texture`: rebuild all C/C++ backends against `sprig.h`.
The ABI version is 4 as of 0.97.0; 0.96.0 introduced this layout but mistakenly retained the old ABI number 3.

## Gaps the Lumina port found

The [Bindless Advantage review](design.md#bindless-advantage) records which device-address and texture-heap
advantages the Lumina adapter already uses: immutable draw-root reuse, mixed-image/unmasked-composite batching
and retained primary texture selectors. Indirect packets and sparse selector updates remain proposals. Functional
upload/draw counters and image comparisons are separate from measured shader performance.

Each gap is what got in the way, and what Sprig does about it. The plan is G3 in [design.md](design.md).

| Gap | What happened | Fix |
|---|---|---|
| The shader is WGSL only | Lumina compiles Slang to SPIR-V. The paint shader (900 lines) was ported by hand, and a hand port drifts. | Done in 0.71.0 ([The shader](#the-shader)). The math is translated to HLSL by naga, and an engine writes only its bindings. The Lumina self-test renders through it. |
| The contract is written in wgpu's words | "Bind group 0 at dynamic offset", "vertex buffer 1": a pointer/bindless engine has to translate each one. | Done in 0.71.0. The header states what each accessor reads first, then gives the wgpu binding as one way to satisfy it. |
| Clip-space y | The WGSL negates y for wgpu. Vulkan's clip space has +y down, so the Slang port must not. | Done in 0.71.0. The header says so, and the HLSL bindings take `SPRIG_CLIP_Y_DOWN`. |
| The root is always cleared | The contract clears the root to the canvas color. An engine overlaying UI on its frame has to load instead, and the canvas color then can't be drawn at all. | Done in 0.72.0 (S4): see-through by default. The root is loaded, or cleared to a backdrop of the host's own, and a canvas color, when there is one, is pass 0's first instance, drawn over what's there. |
| A pass with only a canvas | A backend that opens a target at its first draw never clears a pass whose only item is the host's canvas. The canvas showed last frame's pixels. | Done. The header says to open each target at its start, and since 0.72.1 the C example draws two canvases, a flat one in its own target and a rounded one in a layer. |
| Layer formats | The root is the engine's format (BGRA8 in Lumina). Layers are RGBA8, and the host draws its canvas into whichever one Sprig hands it, so it needs a pipeline for each format. | Done in 0.71.1. `SprigHostPlace::target` says which target the canvas is drawn in, 0 for the backend's own, so the host picks its pipeline by it. |
| Effects | Lumina had no bindings or pipeline for `SPRIG_ITEM_EFFECT`, even after HLSL became available. | Implemented: shared effect math with Lumina bindings, correct instance ranges, per-effect uniforms/scissors, and paint-state restoration. Custom C/C++ registration and a layered GPU/CPU test exercise it. |
| Screen density | Sprig's OS density code (EDID and display APIs) is in Rust in `sprig-host`. A C host has to write its own (Lumina: `GetDeviceCaps`). | Done in 0.71.1 for Windows. `sprig_screen_density_for_window(HWND)` runs the same code, now in `sprig-screen`. Other systems give unknown for now. |
| Keys and wheels | The host maps its key codes to UI Events names and guesses a wheel notch's pixels. | Done in 0.71.1. `sprig_key_name_glfw`, `sprig_key_name_sdl` and `sprig_key_name_win32`, and `sprig_document_wheel_lines` (`SPRIG_WHEEL_LINE`, 40 CSS px a line). |
| GLFW inside the engine | Lumina links GLFW statically inside its runtime DLL. A host calling GLFW directly gets a second, uninitialized copy. | Nothing for Sprig to fix, but a reason the density helper takes a native window handle, not a GLFW one. |
| Building | The engine needs a Rust toolchain to build `sprig_capi.dll`. | Fine for now. Prebuilt libraries could come later. |

## Development inspector

Build `sprig-capi` with `--features inspector` and call `sprig_document_enable_inspector(doc, true)`.
`sprig_inspector_available()` reports the build capability. User 1's **Ctrl+Shift+W** opens/closes the panel;
Escape closes it. Keep forwarding normal input to the owner document: the library routes panel input and
consumes the full picking gesture, while other users keep their own focus. The inspector shows the element
tree, attributes, computed properties, diagnostics and selection bounds. It does not edit the inspected tree.

After each owner update, independently of its returned damage:

```c
sprig_document_update(doc, width, height, scale);
SprigDocument *overlay = sprig_document_inspector(doc);
if (overlay) {
    sprig_core_update(inspector_core, overlay);
    /* Upload inspector_core and draw it over the page with separate backend resources. */
} else {
    /* Retire any inspector backend resources using the engine's normal GPU lifetime rules. */
}
```

The overlay is borrowed: never free, update, edit or send input to it. Read queries, CPU rendering and
`sprig_core_update` are allowed. Fetch it again after each owner input/update; closing destroys it and reopening
has a new document identity. The render core notices that identity, but the host must still manage its GPU
resource lifetimes. The overlay has independent fonts, atlas, damage and input state. It is not part of the
owner's display list or CPU image. Its bounds use the same viewport and pixel scale; an engine that applies an
additional whole-page translation must account for that in its overlay placement and input mapping.

For shipping, omit the `inspector` Cargo feature. The capability query returns false and enabling fails with
`SPRIG_ERROR_STATE`; no reflector or inspector widgets are linked. Cargo features are additive, so check that
another dependency does not enable `reflector`. Lumina additionally compiles out its sample adapter when built
with environment variable `SPRIG_INSPECTOR=0`. See its [README](../examples/lumina/README.md).

The [Godot extension](../examples/godot/README.md#development-inspector) uses the same inspector panel and
input router from Rust. Its `inspector` feature is on by default in the sample; `--no-default-features` removes
the adapter, shortcut and reflector dependency. It renders the overlay into its own RenderingDevice or CPU
texture, at the view's scale.

The [Unreal sample](../examples/unreal/README.md#development-inspector) uses that same panel and input router,
with a separate render target drawn over the page in Slate. The shortcut works while the view has keyboard
focus. Non-Shipping builds include it; Unreal Shipping builds omit the Cargo feature and native overlay code.
The two flavors use separate Rust library directories, including when `FERREAL_SKIP_CARGO=1`.

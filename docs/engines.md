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

The Lumina host is one C++ file of about 1,200 lines. That includes the demo's scene, input, the density query
and a self-test against Sprig's CPU renderer. The backend part (uploads, targets, passes) is about 400 lines.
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
triangle strip with `instanceCount = end - first` and `firstInstance = first`. The shader indexes records by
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
| `sprig_atlas(p)`, `sprig_image(p)` | texel `p` of the mask atlas (its red) and of the image atlas |
| `sprig_layer(p)`, `sprig_mask_layer(p)` | texel `p` of the item's layer and mask textures |

The math is entered through `sprig_vertex(vertex, instance)` and `sprig_fragment(varyings)`. The bindings define
the accessors in the engine's binding model, and add two entry points that build an `Instance` and call the math.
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

A C host isn't limited to markup. `sprig_document_create_element`, `sprig_document_create_text`,
`sprig_document_insert_html`, `sprig_document_move` and `sprig_document_remove` build and change the tree;
`sprig_document_template` and `sprig_document_insert_template` copy a parsed element in with no parsing, for
lists. `sprig_document_parent`, `first_child`, `next_sibling` and `tag` walk it. A `SprigNode` is a 64-bit
handle: it stays its node's while the node is in the page, and a removed node's handle fails with
`SPRIG_ERROR_RANGE`, even after its slot is reused.

Turn on the event log (`sprig_document_set_event_log`) to read what input did once a frame, with
`sprig_document_event_count` and `sprig_document_event`, instead of acting on each `SprigResponse`;
`sprig_document_animation_event` gives where keyframe animations got to. For typing, `sprig_document_text_input`
says which field is being edited and where its caret is (for a system keyboard or an input method's candidate
window), `sprig_document_compose` shows an input method's composition, and `sprig_document_commit_text` takes a
console's text prompt. `sprig_document_add_font` adds a face from memory, and `sprig_document_cursor` names the
mouse pointer to show.

## Gaps the Lumina port found

Each gap is what got in the way, and what Sprig does about it. The plan is G3 in [design.md](design.md).

| Gap | What happened | Fix |
|---|---|---|
| The shader is WGSL only | Lumina compiles Slang to SPIR-V. The paint shader (900 lines) was ported by hand, and a hand port drifts. | Done in 0.71.0 ([The shader](#the-shader)). The math is translated to HLSL by naga, and an engine writes only its bindings. The Lumina self-test renders through it. |
| The contract is written in wgpu's words | "Bind group 0 at dynamic offset", "vertex buffer 1": a pointer/bindless engine has to translate each one. | Done in 0.71.0. The header states what each accessor reads first, then gives the wgpu binding as one way to satisfy it. |
| Clip-space y | The WGSL negates y for wgpu. Vulkan's clip space has +y down, so the Slang port must not. | Done in 0.71.0. The header says so, and the HLSL bindings take `SPRIG_CLIP_Y_DOWN`. |
| The root is always cleared | The contract clears the root to the canvas color. An engine overlaying UI on its frame has to load instead, and the canvas color then can't be drawn at all. | Done in 0.72.0 (S4): see-through by default. The root is loaded, or cleared to a backdrop of the host's own, and a canvas color, when there is one, is pass 0's first instance, drawn over what's there. |
| A pass with only a canvas | A backend that opens a target at its first draw never clears a pass whose only item is the host's canvas. The canvas showed last frame's pixels. | Done. The header says to open each target at its start, and since 0.72.1 the C example draws two canvases, a flat one in its own target and a rounded one in a layer. |
| Layer formats | The root is the engine's format (BGRA8 in Lumina). Layers are RGBA8, and the host draws its canvas into whichever one Sprig hands it, so it needs a pipeline for each format. | Done in 0.71.1. `SprigHostPlace::target` says which target the canvas is drawn in, 0 for the backend's own, so the host picks its pipeline by it. |
| Effects | `SPRIG_ITEM_EFFECT` needs the effect shader, which is WGSL only. The Lumina host skips them. | The effect math is HLSL too since 0.71.0 (`sprig_fx_shader_hlsl`). The Lumina host doesn't draw effects yet. |
| Screen density | Sprig's OS density code (EDID and display APIs) is in Rust in `sprig-host`. A C host has to write its own (Lumina: `GetDeviceCaps`). | Done in 0.71.1 for Windows. `sprig_screen_density_for_window(HWND)` runs the same code, now in `sprig-screen`. Other systems give unknown for now. |
| Keys and wheels | The host maps its key codes to UI Events names and guesses a wheel notch's pixels. | Done in 0.71.1. `sprig_key_name_glfw`, `sprig_key_name_sdl` and `sprig_key_name_win32`, and `sprig_document_wheel_lines` (`SPRIG_WHEEL_LINE`, 40 CSS px a line). |
| GLFW inside the engine | Lumina links GLFW statically inside its runtime DLL. A host calling GLFW directly gets a second, uninitialized copy. | Nothing for Sprig to fix, but a reason the density helper takes a native window handle, not a GLFW one. |
| Building | The engine needs a Rust toolchain to build `sprig_capi.dll`. | Fine for now. Prebuilt libraries could come later. |

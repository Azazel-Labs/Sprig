# Sprig in Lumina

Sprig drawn by a C++ engine's own renderer: [Lumina](https://github.com/MrDrElliot/LuminaEngine) (Vulkan, Slang,
a bindless "no graphics API" RHI). No wgpu: the host takes Sprig's draw data through the C API (`sprig.h`),
uploads it with `RHI::Malloc` and draws it with Sprig's own paint math (`sprig_shader_hlsl`, HLSL that Slang
compiles) and `SprigPaint.slang`, which binds it in Lumina's model. Every draw gets one root block of device
addresses and heap slots, and there are no vertex buffers or descriptor sets.

What it shows:

- A page laid out and animated by Sprig, drawn over the engine's frame (a backdrop and a spinning triangle).
- The page's `<canvas>` with Lumina drawing inside it, between Sprig's passes, clipped to its rounded corners.
- Layers, a mask, gradients, text, a hover transition and a keyframe animation, all through the one pipeline.
- Lumina's window input forwarded to the page: pointer, wheel, keys and text. Density comes from the OS.
- A C immediate-mode panel mounted beside the markup, using the same document, input and renderer.
- A custom C++ effect registered through the C API, with typed CSS inputs, antialiased shapes, gradients,
  dashes and glow. It draws at the root and inside a clipped, filtered opacity layer; the button uses lightning.
- Triangle antialiasing, enabled by default: switch between hard edges and analytic coverage, and adjust its
  transition width from 0.5 to 2 target pixels. This applies to the host's background triangle and its canvas.
- An engine render target sampled by a rounded markup image through a 64-bit texture key, with no atlas copy
  or readback during normal rendering. The same scene updates on the GPU every frame.
- Direct typed effect inputs: the AA width control also sets the custom effect's radius without editing CSS.

`Source/Scene.slang` draws the host's triangle. The AA mode draws a padded quad, computes signed distances
to the triangle edges in target pixels, and blends premultiplied coverage over the backdrop. Padding lets
the outside half of the edge contribute, unlike fading only the fragments inside a rasterized triangle.
It needs no multisampled targets and works inside Sprig's rounded canvas layers. Sprig's own UI edges
already use its paint shader's antialiasing; this switch controls only the host's drawing.

`-selftest` renders at two fixed times offscreen and compares both with Sprig's CPU renderer, including
time-only effect updates. It writes the last frame's
`sprig-gpu.ppm`, `sprig-cpu.ppm` and `sprig-shot.ppm`, and exits non-zero if the frames differ.
It also compares hard triangles and 0.5/2-pixel AA against a CPU reference, writing `triangle-hard.ppm`,
`triangle-aa-half.ppm` and `triangle-aa-wide.ppm`. A mismatch or a missing AA fringe fails the self-test.
The UI comparison draws over opaque black in both renderers, preserving additive light that a transparent
straight-alpha image cannot encode, and requires both root and offscreen effect draws. `CustomEffect.h`
shows the registration, reach and paint callbacks. `SprigFx.slang` binds Sprig's shared effect math to Lumina;
effect draws restore the paint pipeline and scissor before later UI items.
The self-test also compares the engine image against an independent CPU scene reference and requires an
external texture draw. `FSprigBackend::TextureSources` maps keys to borrowed bindless slots; the host keeps
the texture alive and finishes rendering it before Sprig samples it. Rebuild against the new 32-byte
`SprigPassItem` ABI when updating this example.

## Building

1. In Sprig, build the C library: `cargo build --release -p sprig-capi`.
2. Copy this folder to `Engine/Applications/SprigDemo` in a Lumina checkout that `Setup.bat` has set up.
3. Set `SPRIG_ROOT` to the Sprig checkout. Without it, the build looks for Sprig beside the engine's folder.
4. Run `LuminaBuild.bat Build SprigDemo -Configuration=Development`, then
   `Binaries\Windows64\SprigDemo-Editor-Development.exe [-selftest]`.

For iteration with `cargo build -p sprig-capi`, set `SPRIG_PROFILE=debug` before building the demo. The default
is `release`. `Scene.slang`, `SprigPaint.slang` and `SprigFx.slang` are copied beside the executable by the build rules.

## What integrating took

See [docs/engines.md](../../docs/engines.md): what a foreign renderer has to do, and what Sprig changed to make
it easier.

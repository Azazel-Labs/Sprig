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

`-selftest` renders one frame offscreen as well and compares it with Sprig's CPU renderer. It writes
`sprig-gpu.ppm`, `sprig-cpu.ppm` and `sprig-shot.ppm`, and exits non-zero if the frames differ.

## Building

1. In Sprig, build the C library: `cargo build --release -p sprig-capi`.
2. Copy this folder to `Engine/Applications/SprigDemo` in a Lumina checkout that `Setup.bat` has set up.
3. Set `SPRIG_ROOT` to the Sprig checkout. Without it, the build looks for Sprig beside the engine's folder.
4. Run `LuminaBuild.bat Build SprigDemo -Configuration=Development`, then
   `Binaries\Windows64\SprigDemo-Editor-Development.exe [-selftest]`.

## What integrating took

See [docs/engines.md](../../docs/engines.md): what a foreign renderer has to do, and what Sprig changed to make
it easier.

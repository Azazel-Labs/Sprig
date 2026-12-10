# Sprig in Unreal

An Unreal Engine 5.8 project that shows a page written in HTML and CSS over a game. Sprig lays the page out, and
Sprig's own paint shader draws it on Unreal's GPU. The page comes from `USprigView`, a `UCLASS` written in Rust
with [Ferreal](https://github.com/Azazel-Labs/Ferreal).

The project lives outside Sprig's cargo workspace, as `bench/` does: its crate has a `[workspace]` of its own.

## Layout

- `Plugins/SprigUnreal`: the plugin, in two modules.
  - `Source/SprigRender` is plain C++ and loads at `PostConfigInit`, before the engine compiles its global
    shaders. It holds two things:
    - Sprig's paint shader as a global shader. `Shaders/Private/SprigPaint.usf` binds the shader's records as
      byte-address buffers. `SprigPaintMath.ush` is the math itself: `crates/sprig-capi/shaders/sprig_paint.hlsl`,
      copied at build time by `SprigRender.Build.cs`, so it can't drift from the WGSL the wgpu renderer runs.
    - `FSprigRenderer`, a render-graph backend for `sprig::render::RenderCore`. It follows the contract in
      `crates/sprig-capi/src/records.rs`. Buffers and atlases stay on the GPU between frames, and each frame copies
      only the byte ranges and atlas rectangles that the core's writes name. Layers, masks and filters each draw
      into their own transient textures and composite back. A backdrop (`backdrop-filter`) splits its pass: the
      target under the box is copied out, filtered in late passes, and composited back over it.
  - `Source/SprigUnreal` holds `USprigViewBase`, the C++ parent of the Rust class, plus `SSprigView`, its Slate
    widget. The widget ticks the view at its size in pixels and draws the render target. It also forwards the
    pointer, wheel, keys, text and focus. Whatever the page doesn't take passes on to the game.
  - `Rust/`: the `sprig-unreal` crate.
    - `src/lib.rs` defines `USprigView`. It owns a `Document`, turns Unreal's input into `sprig::Input`, and runs
      the demo's button.
    - `src/frame.rs` keeps a `RenderCore` up to date with `Damage`: it patches, splices or rebuilds as needed. It
      also hands each frame to the C++. Overlapping writes are merged first, because the render graph may reorder
      copies into the same buffer.
    - `src/keys.rs` maps `FKey` names to UI Events names.
    - `src/selftest.rs` holds the selftest.
- `Source/SprigUnrealGame`: the demo. `USprigDemo` is a world subsystem. It spins a cube and puts `Pages/demo.html`
  over the viewport.

## Building

You need Unreal Engine 5.8, Rust (stable, Sprig's MSRV or newer), and Ferreal checked out next to Sprig, as
`../Ferreal` from the repository root. The plugin's `Build.cs` runs cargo, and cargo's build script writes the
generated C++.

```
"C:\Program Files\Epic Games\UE_5.8\Engine\Build\BatchFiles\Build.bat" SprigUnrealEditor Win64 Development -Project=%CD%\SprigUnreal.uproject
```

To open the project in the editor, run `SprigUnreal.uproject`. To play it without the editor:

```
"C:\Program Files\Epic Games\UE_5.8\Engine\Binaries\Win64\UnrealEditor.exe" %CD%\SprigUnreal.uproject -game -windowed -ResX=1280 -ResY=720
```

## The selftest

```
"C:\Program Files\Epic Games\UE_5.8\Engine\Binaries\Win64\UnrealEditor-Cmd.exe" %CD%\SprigUnreal.uproject -game -RenderOffscreen -ResX=1280 -ResY=720 -unattended -nosplash -nosound -stdout -FullStdOutLogOutput -SprigSelftest
```

The game starts with a real RHI (Direct3D 12) and no window, then draws 40 frames. Next it renders Sprig's test
pages on the GPU through `FSprigRenderer` and compares each frame, pixel by pixel, with Sprig's CPU renderer. The
pages are:

- the feature page from Sprig's wgpu parity test: text, gradients, borders, shadows, opacity, an isolated layer, a
  clip and a transform;
- the filter page: blur, drop-shadow and color matrices under clips, transforms and opacity;
- the backdrop page: `backdrop-filter` blurs, saturate, invert and drop-shadow, turned, faded and clipped;
- a changing page, at 1.5x, edited frame after frame (hover, class changes, text, a backdrop's filter). Each
  change goes through the incremental path: what was uploaded is patched, not sent again;
- the live demo page, as the view last drew it.

Each frame is held to the bar Sprig's own GPU tests use: at most 0.1% of pixels may differ by more than 3 in any
channel. The test logs one line with each frame's numbers, `SPRIG SELFTEST: PASS ...` or `SPRIG SELFTEST: FAIL ...`.
It exits with status 0 when every frame passed and 1 otherwise.

A frame that fails names where its pixels are off and their colors there. `-SprigShot=shot.png` saves a
screenshot of the viewport, page and scene together, after 30 frames; without `-SprigSelftest` the game then quits.

`cargo test` in `Plugins/SprigUnreal/Rust` runs the crate's own tests without Unreal: write merging, pass
encoding, key names and the demo page.

## Not drawn yet

- `<canvas>` host items (`PassItem::Host`): the engine's own drawing inside a page.
- Registered `sprig-fx` effects (`PassItem::Effect`), which need the effect pipeline.

Pages that use either still draw everything else, and the backend logs a warning.

# Sprig in Godot

Sprig pages in Godot 4, through [godot-rust](https://github.com/godot-rust/gdext). It's a GDExtension
(a `cdylib`) with one node, `SprigView`, a `Control` that owns a Sprig `Document`. The node loads an HTML file
and its CSS, forwards Godot's input to it and shows the page. Godot's own `RenderingDevice` draws it with
Sprig's paint and effect shaders into a `Texture2DRD`. No wgpu.

The example project draws a page over a 3D scene: a sky, a light and a spinning cube, rendered in a
SubViewport the page is drawn over, so the page's glass (`backdrop-filter`) blurs the scene too. The page's
buttons are wired to GDScript through the `activated` signal.

## Building and running

You need Rust 1.93 or newer and Godot 4.4 or newer (tested with 4.7.2).

```sh
cd examples/godot
cargo build                    # or --release; sprig.gdextension knows both
godot --headless --path project --import  # once: Godot registers the extension and the scripts
godot --path project
```

Importing works headless, but drawing needs a real GPU driver, so run the scene itself in a window. Vulkan is
the default (`--rendering-driver d3d12` works too on Windows).

This crate is outside Sprig's workspace, like `bench/`: it has its own `Cargo.lock`, and `cargo build` at the
repository root doesn't build it.

## Using the node

Add a `SprigView` to a scene and set its properties:

| Property | Meaning |
|---|---|
| `page` | The HTML file. `res://` and `user://` paths work, and the page's stylesheets, images and animations load from beside it. |
| `gpu` | Draw on the `RenderingDevice` (the default). Off, or when the device can't be had (the Compatibility renderer), the page is drawn by Sprig's CPU renderer into an `ImageTexture`. |
| `zoom` | CSS pixels to device pixels. The page is laid out at the node's size divided by it. |
| `scene` | Optional: a SubViewport the page is drawn over. The node keeps it the node's size. On the GPU its picture is copied into the page's texture first (opaque), so `backdrop-filter` sees it. It's a frame behind, because the node draws before the viewport renders. |

From GDScript: `reload()`, `set_element_text(id, text)` and `set_element_class(id, class, on)`. The
`activated(id)` signal fires when an element with an `id` is clicked or a form is submitted. See
[demo.gd](project/demo.gd).

The node takes the mouse, the wheel and keys while it has focus. It shows the page's CSS cursor, uses Godot's
clipboard and gets the screen density from `DisplayServer.screen_get_dpi`.

## The self-test

```sh
godot --path project res://selftest.tscn [--rendering-driver d3d12] [-- --sprig-save]
```

It opens a window, draws 14 pages (the pages in `project/pages` and several of `examples/`) on the GPU, reads
each frame back and compares it with Sprig's CPU renderer. Then it changes each page and compares again: a
class change, a text change, a hover, and a wheel scroll where the page scrolls. These cover the full,
paint-only and nothing-changed paths. It prints one line a check and exits by itself with
`SPRIG SELFTEST PASSED` (exit code 0) or `FAILED` (exit code 1). A check fails if the frames differ by more
than 3 in a channel, or more than 1 pixel in 1,000 differs by more than 2. With `-- --sprig-save`, or when a
check fails, it writes both frames as PNGs to `user://sprig-selftest/`.

[selftest.html](project/pages/selftest.html) covers gradients (linear, radial, conic), an isolated layer
and plain opacity, a rounded clip, transforms, a box shadow, a transition, `filter` (blur, drop-shadow,
grayscale, sepia, hue-rotate, saturate, contrast), `backdrop-filter` (over the page and inside an isolated
layer), an image, inline SVG, a dashed border and styled text.

## How it's put together

| File | Does |
|---|---|
| [view.rs](src/view.rs) | `SprigView`: properties, the frame loop, input, the signal |
| [page.rs](src/page.rs) | Opens a document from Godot's file system, runs a frame, the CPU fallback |
| [sync.rs](src/sync.rs) | Keeps a `RenderCore` in step with the document through `sprig::ScaledList`: a time step, a patch, a splice or a full build |
| [gpu.rs](src/gpu.rs) | The `RenderingDevice` backend: buffers, atlases, layer targets, pipelines and passes |
| [gpu/backdrop.rs](src/gpu/backdrop.rs) | `backdrop-filter`: the copy of what's under the box, and the filter passes after it |
| [shader.rs](src/shader.rs) | Translates the shaders to SPIR-V with naga, one module a stage |
| [paint_godot.wgsl](src/paint_godot.wgsl), [fx_godot.wgsl](src/fx_godot.wgsl) | Bindings for Sprig's shader math in Godot's model |
| [scene_godot.wgsl](src/scene_godot.wgsl) | Copies the `scene` into the page's texture |
| [input.rs](src/input.rs) | Godot input events, key names and cursors in Sprig's terms |
| [selftest.rs](src/selftest.rs) | `SprigSelftest` |

`RenderingDevice` has no dynamic uniform offsets and no base instance, so the bindings read every record from
storage buffers, and each draw gets a 16-byte push constant with its first instance and its pass's globals
slot. The shader math is Sprig's own (`sprig::render::SHADER_CORE` and `sprig::fx::SHADER_CORE`). Only the
bindings are written here, so the two can't drift. Each frame copies only what Sprig lists as written:
contiguous buffer writes go in one `buffer_update`, and atlas writes are packed into one staging texture and
copied into place. A backdrop closes the target's draw list, copies the region under the box with
`texture_copy`, draws its filter passes, and opens the list again over what it holds.

The node renders on the main thread, through the main `RenderingDevice`, in `_process`. That works with
Godot's default thread model. With the render thread separate, the calls would have to move to
`RenderingServer.call_on_render_thread`.

## Not done yet

- `<canvas>` elements for the game to draw in are skipped (Sprig's host items).
- No input-method composition: text comes from key events' unicode.
- `zoom` doesn't follow the window's content scale on its own.
- The node redraws every frame (as Sprig hosts do), and re-uploads only what changed.

# sprig-bench

Sprig against the UI libraries it means to beat, scene by scene. The same UI is built in each, and each frame
is timed on the CPU the way an app would run it:

- **Sprig:** change the document, `Document::update`, then upload what changed with the GPU renderer
  (`Renderer::patch` or `Renderer::prepare`).
- **Sprig im** (Sprig's immediate mode, `sprig-im`): build the whole UI with widget calls, which change the
  document only where a widget changed, then update and upload as Sprig does. Its lists build only the rows in
  view, with space for the rest, as a list clipper does.
- **Dear ImGui** (through `dear-imgui-rs`): submit the whole UI, generate the frame's draw data, and upload its
  vertices and indices.
- **egui:** run the whole UI, tessellate its shapes into meshes, and upload their vertices and indices.

Every library uploads the same way, on the same device: written into a wgpu staging belt with the copies into
its GPU buffers recorded, as their wgpu renderers do, and submitted after the timed frame
([`src/upload.rs`](src/upload.rs)). The immediate mode libraries upload their whole frame, as they must; Sprig
uploads what changed. Without a GPU adapter no library uploads, and the run says so.

This is a workspace of its own, so these libraries never become dependencies of Sprig's crates.

| Scene | What changes each frame |
|---|---|
| Idle | Nothing, on a dashboard of 1,500 cards (about 10,500 Sprig nodes). |
| Hover | The pointer moves to the next of 1,000 buttons with hover styles. |
| Live numbers | All 1,000 numbers of a table. |
| Restyle | The dashboard switches between light and dark themes. |
| Resize | The dashboard's window switches between 1,600 and 1,400 pixels wide. |
| Startup | Everything: from nothing to the dashboard's first frame. Held to a 33 ms budget, not raced: the run says whether each library is within it. |
| Spinners | 100 animated spinners (a turning, growing arc and a pulsing dot), a Lottie animation in Sprig. |
| Scrolling | The scroll offset of a list of 10,000 rows. |
| Long list | The scroll offset of a list of 1,000,000 rows, with rows only for what's in view: a `VirtualList` in Sprig, a list clipper in Dear ImGui, `show_rows` in egui. |
| Feed | A list of 200 rows where every frame a new row comes in at the top and the oldest leaves at the bottom, with rows only for what's in view: a `VirtualList` in Sprig, with the item inserted at the top and the oldest removed, the rows' text kept in a ring in Dear ImGui (a list clipper) and egui (`show_rows`). |

For each, the table reports the median and 99th percentile CPU time per frame, heap allocations per frame, and
the bytes the frame hands the GPU (vertices and indices, texture updates, or Sprig's instance records).

## Running it

Timings come from the [Bench workflow](../.github/workflows/bench.yml) on GitHub's runners. A developer
machine's numbers say more about the machine than the code, so locally run it only to check that it works:

```sh
cargo run -- --smoke                 # a few frames of each scene: allocations and bytes, no timings
cargo run --release -- --scene hover # one scene
```

GPU time per frame, and the animating scene from the design, come with the milestones that build them.

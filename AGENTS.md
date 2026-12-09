# Sprig project guidance

Sprig is a UI system written in HTML and CSS conventions for agents to author. [`docs/design.md`](docs/design.md)
has the plan, the subset and the milestones; read it before changing what Sprig supports.

## Keep the subset honest

- **Only what runs fast.** Add a CSS feature when it can be computed, laid out and painted without a slow path. If
  it can't, it goes in `UNSUPPORTED` (in `crates/sprig-style/src/props/table.rs`) with a reason.
- **Nothing is silently ignored.** Anything Sprig doesn't use is a diagnostic with a code, a span and, where there's
  one, a fix: unknown and invalid input is an error, planned features are warnings naming their milestone, and
  unsupported ones are warnings saying why. When support changes, update the property and element tables (which
  `sprig spec` prints), the README's "What it supports", and the subset in design.md.
- **Where Sprig supports a property, it means what CSS means.** Differences from browsers go in the Status section
  of design.md until they're fixed.
- **Layout matches the browser.** `conform/` lays out pages Chrome measured and compares every box (see the
  README's Conformance section). A change that makes a listed case fail breaks `cargo test`; when a change makes
  more pass, run `cargo run -p sprig-conform --release -- --bless` and commit `conform/passing.txt` with it.
- **The examples check clean.** `sprig-document`'s tests open every `examples/*.html` and fail on any diagnostic, and CI
  renders them.

## Code

- The dependencies are glyphux-gpu, png, wgpu, bytemuck, winit (the host), smallvec (`sprig-flow`'s grids) and rayon
  (`sprig-jobs`' default pool, feature `threads`). Ask before adding another. Work split across threads goes through
  `sprig_jobs::split`, and its results are applied in order, so the frame is the same on one thread or many: test
  it on a pool of several threads against a fresh frame. `sprig-flow`, the box layout, is Sprig's own: it began as a copy of taffy and keeps
  taffy's MIT license and notice (`crates/sprig-flow/LICENSE`).
- `crates/sprig-render/src/paint.wgsl` ports the coverage math of `crates/sprig-paint/src/cpu.rs` and `cpu/`: change them
  together. `sprig-wgpu`'s parity test renders every example and a page of every item kind both ways and fails
  when they differ by more than rounding (`SPRIG_PARITY_IMAGES=1` keeps the images).
- The workspace lints forbid `unsafe`, except in `sprig-capi`, the C boundary, where each block says why it's sound.
  `crates/sprig-capi/include/sprig.h` is generated from that crate's sources: after changing its public items, run
  `cargo run -p sprig-capi-gen` and commit the header (a test and CI fail when it's stale).
- **Sprig is one library from outside.** `sprig-ui` (used as `sprig`) re-exports every crate; what a user needs is
  reachable through it, and features (`wgpu`, `window`) add the GPU renderer and the window. The CLI, the web
  renderer, conformance and the bench depend on `sprig-ui` alone, as a user would; only the core's own crates (the
  host, the renderer's tests) use `sprig-document` directly. With no features, nothing GPU- or window-specific is
  compiled: engines with renderers of their own read the display list or frame deltas, or draw the render core.
- **The GPU renderer is a core and backends.** `sprig-render` holds everything that doesn't call a GPU API: records,
  builds and patches, atlas packing, passes, the shader. `sprig-wgpu` only grows buffers and textures, copies the
  core's writes and replays its passes. New GPU work goes in the core unless it is a GPU call, so every backend
  gets it; nothing in `sprig-render` may name wgpu.
- **Incremental paths match a fresh frame.** `sprig-document`'s tests apply changes to a live document and compare
  `Document::update`'s frame with `Document::frame`'s after each one; the GPU parity test does the same for
  patched instances. A new mutation, cache or in-place update gets the same kind of test.
- **No Rust file over 1500 lines.** Split a long file into modules by what its parts do, and move a big test
  block to its own `tests.rs`. `scripts/long-files.py` checks this in CI; the files that were longer when the limit
  came in are listed in `scripts/long-files.txt` and may only shrink.
- `bench/` is a workspace of its own: Dear ImGui and egui are its dependencies only, never the crates'. Its
  `--smoke` run prints allocations and bytes, which don't depend on the machine, so it's fine to run locally.
- Timing and profiling run on CI runners, never on a developer machine.

## Releases

The `[workspace.package]` version in Cargo.toml is the one source of truth; see [RELEASING.md](RELEASING.md). Raise
it with `scripts/bump.sh`, add the version's section to CHANGELOG.md in the same commit, and push. Nothing is
published to crates.io yet.

## Commits

- Write the subject as a sentence about what changed for someone using Sprig, not which files moved.
- Formatting-only commits go in `.git-blame-ignore-revs`.
- Don't add AI attribution to commits or PR descriptions.

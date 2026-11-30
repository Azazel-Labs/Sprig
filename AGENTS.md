# Sprig project guidance

Sprig is a UI system written in HTML and CSS conventions for agents to author. [`docs/design.md`](docs/design.md)
has the plan, the subset and the milestones; read it before changing what Sprig supports.

## Keep the subset honest

- **Only what runs fast.** Add a CSS feature when it can be computed, laid out and painted without a slow path. If
  it can't, it goes in `UNSUPPORTED` (in `crates/sprig-style/src/props.rs`) with a reason.
- **Nothing is silently ignored.** Anything Sprig doesn't use is a diagnostic with a code, a span and, where there's
  one, a fix: unknown and invalid input is an error, planned features are warnings naming their milestone, and
  unsupported ones are warnings saying why. When support changes, update the property and element tables (which
  `sprig spec` prints), the README's "What it supports", and the subset in design.md.
- **Where Sprig supports a property, it means what CSS means.** Differences from browsers go in the Status section
  of design.md until they're fixed.
- **The examples check clean.** `sprig-ui`'s tests open every `examples/*.html` and fail on any diagnostic, and CI
  renders them.

## Code

- The dependencies are taffy, glyphux-gpu, png, wgpu, bytemuck and winit (the host). Ask before adding another.
- `crates/sprig-wgpu/src/paint.wgsl` ports the coverage math of `crates/sprig-paint/src/cpu.rs`: change them
  together. `sprig-wgpu`'s parity test renders every example and a page of every item kind both ways and fails
  when they differ by more than rounding (`SPRIG_PARITY_IMAGES=1` keeps the images).
- The workspace lints forbid `unsafe`.
- Timing and profiling run on CI runners, never on a developer machine.

## Releases

The `[workspace.package]` version in Cargo.toml is the one source of truth; see [RELEASING.md](RELEASING.md). Raise
it with `scripts/bump.sh`, add the version's section to CHANGELOG.md in the same commit, and push. Nothing is
published to crates.io yet.

## Commits

- Write the subject as a sentence about what changed for someone using Sprig, not which files moved.
- Formatting-only commits go in `.git-blame-ignore-revs`.
- Don't add AI attribution to commits or PR descriptions.

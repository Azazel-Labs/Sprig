# Sprig performance history

Data for the [performance history page](https://azazel-labs.github.io/Sprig/history/), written by the Bench
workflow (`.github/workflows/bench.yml`) when a release is tagged. Nothing here is edited by hand.

- `index.json`: every version measured, oldest first, with its records; every hardware setup measured, with how
  many versions each has; and which version the video shows.
- `runs/<version>/<platform>@<hardware>.json`: one runner's numbers for that version, on one hardware setup: its
  CPU model and graphics device, such as `amd-epyc-9v74+llvmpipe` (see `bench/history/README.md` on `main`).
- `batches/<id>/<platform>.json`: commits measured back to back on one machine with the release they're compared
  with, for the commit points between releases.
- `video/scenes.mp4`: what every scene draws, in the newest release stored; `video/scenes.json` says where each
  scene starts in it.

The branch is a single commit, replaced each time a release is stored, so it stays small to clone.

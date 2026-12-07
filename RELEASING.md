# Releasing Sprig

The `[workspace.package]` version in Cargo.toml is the one source of truth, and every crate shares it. After CI
passes on a push to `main`, the
[Auto release workflow](https://github.com/Azazel-Labs/Sprig/actions/workflows/auto-release.yml) reads it: if no
`vX.Y.Z` tag has that version yet, it tags the commit and releases it; otherwise it does nothing. So to release,
raise the version and push:

```sh
scripts/bump.sh minor          # or patch, major, or an exact version such as 1.0.0-rc.1
# add the "## 0.2.0 — …" section to CHANGELOG.md
git commit -am "Release 0.2.0"
git push
```

`scripts/bump.sh` sets the version in Cargo.toml, moves the version on the crates' path dependencies with it, and
updates Cargo.lock. Leave the version alone to let changes collect; they go out with the next version pushed.
Nothing is committed back to `main`, and if CI fails nothing is tagged: the next push that passes releases the
version then. A version behind the newest tag fails the workflow rather than releasing.

## What a release has

The [Release workflow](https://github.com/Azazel-Labs/Sprig/actions/workflows/release.yml) checks that the tag's
version matches Cargo.toml and has a CHANGELOG.md section, then publishes the GitHub release with that section as
the notes. No built copies are attached: Sprig is used from source. To retry, use **Actions → Release → Run
workflow** with the existing tag; a version already released isn't touched, so a fix needs a new version.

## crates.io

Not yet. The crates are named and versioned so they can be published together (each depends on the others by path
and version), but no workflow publishes them.

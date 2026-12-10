#!/usr/bin/env bash
# Raise Sprig's version in Cargo.toml, the one place it's set, and Cargo.lock with it. Once a commit that changes
# it is pushed to main and passes CI, CI tags that commit vX.Y.Z and releases it.
#
#   scripts/bump.sh patch        # 1.2.3 -> 1.2.4 (1.3.0-rc.1 -> 1.3.0)
#   scripts/bump.sh minor        # 1.2.3 -> 1.3.0
#   scripts/bump.sh major        # 1.2.3 -> 2.0.0
#   scripts/bump.sh 2.0.0-rc.1   # exactly this
#
# Then add the version's section to CHANGELOG.md, commit (git commit -am "Release X.Y.Z") and push.
set -euo pipefail

SECTION='workspace.package'   # the Cargo.toml table that holds the version

usage() { sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
die() { echo "bump: $*" >&2; exit 1; }
semver='^([0-9]+)\.([0-9]+)\.([0-9]+)(-[0-9A-Za-z.-]+)?$'

[ $# -eq 1 ] || usage
cd "$(git rev-parse --show-toplevel)"
current="$(sed -n "/^\[$SECTION\]/,/^\[/ s/^version = \"\([^\"]*\)\".*/\1/p" Cargo.toml | head -1)"
[[ "$current" =~ $semver ]] || die "Cargo.toml's [$SECTION] version, '$current', isn't X.Y.Z"
major="${BASH_REMATCH[1]}" minor="${BASH_REMATCH[2]}" patch="${BASH_REMATCH[3]}" pre="${BASH_REMATCH[4]}"

case "$1" in
  patch) if [ -n "$pre" ]; then next="$major.$minor.$patch"; else next="$major.$minor.$((patch + 1))"; fi ;;
  minor) next="$major.$((minor + 1)).0" ;;
  major) next="$((major + 1)).0.0" ;;
  -*) usage ;;
  *) next="${1#v}"; [[ "$next" =~ $semver ]] || die "'$1' isn't patch, minor, major or a version like 1.2.3" ;;
esac

# Newer: a higher X.Y.Z, or the same one as a release of its pre-release, or a later pre-release of it.
base() { echo "${1%%-*}"; }
newer=false
if [ "$(base "$next")" != "$(base "$current")" ]; then
  [ "$(printf '%s\n%s\n' "$(base "$current")" "$(base "$next")" | sort -V | tail -1)" = "$(base "$next")" ] && newer=true
elif [[ "$current" == *-* && "$next" != *-* ]]; then
  newer=true
elif [[ "$current" == *-* && "$next" == *-* && "$current" != "$next" ]]; then
  [ "$(printf '%s\n%s\n' "$current" "$next" | sort -V | tail -1)" = "$next" ] && newer=true
fi
$newer || die "$next isn't newer than Cargo.toml's $current"
git rev-parse -q --verify "refs/tags/v$next" >/dev/null && die "v$next is already released"

sed -i "/^\[$SECTION\]/,/^\[/ s/^version = \"[^\"]*\"/version = \"$next\"/" Cargo.toml
# The crates depend on each other by path and version (so they can be published together), and Cargo can't take that
# version from the workspace, so those requirements move here too.
sed -i -E "/path = /s/version = \"=?${current//./\\.}\"/version = \"$next\"/" Cargo.toml
# CI and releases build with --locked, so the lockfile moves with it; only Sprig's own entries change.
cargo update --workspace --quiet
# The bench and the engine examples are workspaces of their own, each with a lockfile naming Sprig's crates.
for dir in bench examples/godot examples/unreal/Plugins/SprigUnreal/Rust; do
  [ -f "$dir/Cargo.lock" ] && (cd "$dir" && cargo update --workspace --offline --quiet)
done

echo "Sprig is $next (was $current). Add its CHANGELOG.md section, commit (git commit -am \"Release $next\") and push"
echo "to main: once CI passes, that commit is tagged v$next and released."

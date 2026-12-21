#!/bin/sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
g() { git -C "$root" "$@"; }

[ "$(g branch --show-current)" = main ] || { echo "not on main" >&2; exit 1; }
g diff --quiet HEAD -- Cargo.toml Cargo.lock || { echo "Cargo.toml or Cargo.lock has uncommitted changes" >&2; exit 1; }
g fetch -q origin main
[ "$(g merge-base HEAD origin/main)" = "$(g rev-parse origin/main)" ] || { echo "behind origin/main, pull first" >&2; exit 1; }

current=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)
IFS=. read -r major minor patch <<EOF
$current
EOF

case "${1:-patch}" in
  patch) next="$major.$minor.$((patch + 1))" ;;
  minor) next="$major.$((minor + 1)).0" ;;
  major) next="$((major + 1)).0.0" ;;
  [0-9]*.[0-9]*.[0-9]*) next="$1" ;;
  *) echo "usage: scripts/release.sh [patch|minor|major|X.Y.Z]" >&2; exit 1 ;;
esac

g rev-parse -q --verify "refs/tags/v$next" >/dev/null && { echo "v$next already exists" >&2; exit 1; }

echo "$current -> $next"
sed -i.bak "s/^version = \"$current\"$/version = \"$next\"/" "$root/Cargo.toml"
rm "$root/Cargo.toml.bak"
cargo check -q --manifest-path "$root/Cargo.toml"
g commit -q -m "v$next" -- Cargo.toml Cargo.lock
g tag "v$next"
g push -q origin main "v$next"
echo "pushed v$next: https://github.com/not-manu/meowgit/actions"

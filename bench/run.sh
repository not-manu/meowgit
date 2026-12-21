#!/bin/sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work="$root/.tmp/bench"
mkdir -p "$work/bin" "$work/repos"

quick=
if [ "${1:-}" = --quick ]; then
  quick=1
  shift
fi

os=$(uname -s | tr "[:upper:]" "[:lower:]")
arch=$(uname -m | sed "s/aarch64/arm64/")
case "$os-$arch" in
  darwin-arm64) target=aarch64-apple-darwin gitui_asset=gitui-mac.tar.gz ;;
  linux-x86_64) target=x86_64-unknown-linux-gnu gitui_asset=gitui-linux-x86_64.tar.gz ;;
  *) echo "unsupported platform $os-$arch" >&2; exit 1 ;;
esac

latest() {
  curl -fsSLI -o /dev/null -w "%{url_effective}" "https://github.com/$1/releases/latest" | sed "s#.*/tag/##"
}

download() {
  dir="$work/bin/$1-$3"
  [ -d "$dir" ] && return
  rm -rf "$dir.part"
  mkdir -p "$dir.part"
  curl -fsSL -o "$dir.archive" "https://github.com/$2/releases/download/$3/$4"
  case "$4" in
    *.zip) unzip -q "$dir.archive" -d "$dir.part" ;;
    *) tar -xf "$dir.archive" -C "$dir.part" ;;
  esac
  mv "$dir.part" "$dir"
}

binary() {
  found=$(find "$work/bin/$1" -type f -name "$2")
  chmod +x "$found"
  echo "$found"
}

fixture() {
  repo="$work/repos/$1"
  if [ ! -f "$repo/.git/bench-ready" ]; then
    rm -rf "$repo"
    git clone -q --branch "$3" "$2" "$repo" 2>/dev/null
    git -C "$repo" remote remove origin
    git -C "$repo" switch -q -c bench
    git -C "$repo" config user.name bench
    git -C "$repo" config user.email bench@example.com
    git -C "$repo" config commit.gpgsign false
    mkdir -p "$repo/bench"
    for i in $(seq 100 199); do
      {
        echo "pub const MARKER: &str = \"bench-diff-$i\";"
        sed -n 1,80p "$root/bench/sample.rs"
      } > "$repo/bench/step_$i.rs"
      git -C "$repo" add "bench/step_$i.rs"
      git -C "$repo" commit -q --no-verify -m "step $i"
    done
    echo "bench-dirty-diff" >> "$repo/README.md"
    touch "$repo/.git/bench-ready"
  fi
  git -C "$repo" status >/dev/null
}

measure() {
  uv run -q --no-project --with pyte "$root/bench/run.py" --work "$work" "$@"
}

cargo build --release -q --manifest-path "$root/Cargo.toml"
fixture ratatui https://github.com/ratatui/ratatui ratatui-v0.30.0
fixture git https://github.com/git/git v2.50.0

if [ "$quick" ]; then
  release=$(latest not-manu/meowgit)
  download meowgit not-manu/meowgit "$release" "meowgit-$target.tar.xz"
  measure \
    --tool "meowgit@new=$root/target/release/mg" \
    --tool "release@$release=$(binary "meowgit-$release" mg)" \
    --runs 10 --scrolls 3 "$@"
  exit
fi

[ $# -gt 0 ] || set -- --readme "$root/bench/README.md"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)
lazygit=$(latest jesseduffield/lazygit)
gitui=$(latest gitui-org/gitui)
gitu=$(latest altsem/gitu)
tig=$(latest jonas/tig)
download lazygit jesseduffield/lazygit "$lazygit" "lazygit_${lazygit#v}_${os}_${arch}.tar.gz"
download gitui gitui-org/gitui "$gitui" "$gitui_asset"
download gitu altsem/gitu "$gitu" "gitu-$gitu-$target.zip"
download tig jonas/tig "$tig" "$tig.tar.gz"
tigsrc="$work/bin/tig-$tig/$tig"
[ -x "$tigsrc/src/tig" ] || make -C "$tigsrc" > "$work/tig-build.log" 2>&1 </dev/null

measure \
  --tool "meowgit@$version=$root/target/release/mg" \
  --tool "lazygit@${lazygit#v}=$(binary "lazygit-$lazygit" lazygit)" \
  --tool "gitui@${gitui#v}=$(binary "gitui-$gitui" gitui)" \
  --tool "gitu@${gitu#v}=$(binary "gitu-$gitu" gitu)" \
  --tool "tig@${tig#tig-}=$tigsrc/src/tig" "$@"

#!/bin/sh
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work="$root/.tmp/bench"
mkdir -p "$work/bin" "$work/repos"

cargo build --release -q --manifest-path "$root/Cargo.toml"

latest() {
  curl -fsSLI -o /dev/null -w "%{url_effective}" "https://github.com/$1/releases/latest" | sed "s#.*/tag/##"
}

download() {
  dir="$work/bin/$1-$3"
  [ -d "$dir" ] && return
  mkdir -p "$dir.part"
  curl -fsSL -o "$dir.archive" "https://github.com/$2/releases/download/$3/$4"
  case "$4" in
    *.zip) unzip -q "$dir.archive" -d "$dir.part" ;;
    *) tar -xzf "$dir.archive" -C "$dir.part" ;;
  esac
  mv "$dir.part" "$dir"
}

os=$(uname -s | tr "[:upper:]" "[:lower:]")
arch=$(uname -m | sed "s/aarch64/arm64/")
case "$os-$arch" in
  darwin-arm64) gitui_asset=gitui-mac.tar.gz gitu_target=aarch64-apple-darwin ;;
  darwin-x86_64) gitui_asset=gitui-mac-x86.tar.gz gitu_target=x86_64-apple-darwin ;;
  linux-x86_64) gitui_asset=gitui-linux-x86_64.tar.gz gitu_target=x86_64-unknown-linux-gnu ;;
  *) echo "unsupported platform $os-$arch" >&2; exit 1 ;;
esac

lazygit=$(latest jesseduffield/lazygit)
gitui=$(latest gitui-org/gitui)
gitu=$(latest altsem/gitu)
tig=$(latest jonas/tig)
download lazygit jesseduffield/lazygit "$lazygit" "lazygit_${lazygit#v}_${os}_${arch}.tar.gz"
download gitui gitui-org/gitui "$gitui" "$gitui_asset"
download gitu altsem/gitu "$gitu" "gitu-$gitu-$gitu_target.zip"
download tig jonas/tig "$tig" "$tig.tar.gz"
gitubin=$(find "$work/bin/gitu-$gitu" -type f -name gitu)
chmod +x "$gitubin"
tigsrc="$work/bin/tig-$tig/$tig"
[ -x "$tigsrc/src/tig" ] || make -C "$tigsrc" > "$work/tig-build.log" 2>&1 </dev/null

fixture() {
  repo="$work/repos/$1"
  [ -f "$repo/.git/bench-ready" ] && return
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
  git -C "$repo" status >/dev/null
  touch "$repo/.git/bench-ready"
}

fixture ratatui https://github.com/ratatui/ratatui ratatui-v0.30.0
fixture git https://github.com/git/git v2.50.0

uv run -q --no-project --with pyte "$root/bench/run.py" \
  --work "$work" \
  --tool "meowgit=$root/target/release/mg" \
  --tool "lazygit=$work/bin/lazygit-$lazygit/lazygit" \
  --tool "gitui=$work/bin/gitui-$gitui/gitui" \
  --tool "gitu=$gitubin" \
  --tool "tig=$tigsrc/src/tig" "$@"

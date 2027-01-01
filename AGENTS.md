# mg

- After every commit, run `cargo build --release`. The `mg` on PATH runs
  `target/release/mg` (or `target/debug/mg` if that is newer), so without a
  rebuild I keep using the old version.
- Ship with `scripts/release.sh [patch|minor|major]`.

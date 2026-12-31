# imgconv

GUI and CLI app that converts image files between formats.

## Stack

- Rust (edition 2024, stable toolchain), built with Cargo.
- Image decoding/encoding: `image`, plus `gif` and `png` for animations.
- GUI: `eframe` (egui); native file and message dialogs: `rfd`.
- CLI: `clap` (derive) in `src/cli.rs`.
- Format: `rustfmt`. Lint: `clippy`.

## Layout

- `src/lib.rs` — library crate exposing the `cli`, `convert` and `gui` modules.
- `src/convert.rs` — conversion logic, shared by both front ends.
- `src/cli.rs` — CLI entry point; `--gui` launches the GUI.
- `src/gui.rs` — eframe app.
- `src/main.rs` — `imgconv` binary (CLI).
- `src/bin/imgconv-gui.rs` — `imgconv-gui` binary (GUI, no console window on Windows).
- `build.rs` — embeds the version info and `assets/icon.ico` in the Windows executables.
- `.cargo/config.toml` — links the C runtime statically on Windows.
- `.github/workflows/release.yml` — builds the Windows zip and publishes it to GitHub and itch.io for `v*` tags.
- `CHANGELOG.md` — user-facing changes; each version's section becomes its GitHub release text.
- `about.toml`, `about.hbs` — `cargo about` config and template for third-party licences.

## Commands

```sh
cargo run                                      # run CLI
cargo run -- --gui                             # run GUI
cargo run --bin imgconv-gui                    # run GUI without a console window
cargo fmt                                      # format
cargo clippy --all-targets -- -D warnings      # lint
cargo test                                     # run tests

# third-party licence report (needs `cargo install cargo-about`)
cargo about generate --locked --fail about.hbs -o license.html
```

## Releases

Versions follow SemVer and live only in `Cargo.toml`: major for a breaking CLI change, minor
for new formats or features, patch for fixes. Staying on 0.x for now.

1. Bump `version` in `Cargo.toml` and run `cargo build` to update `Cargo.lock`. In
   `CHANGELOG.md`, move the `Unreleased` entries to a dated section for the version and update
   the links at the bottom. Merge to `main`.
2. Try the build without releasing: `gh workflow run release.yml`. The zip is attached to the
   run as an artifact. Smoke test it: the GUI opens without a console, the CLI converts a few
   files including an animation, and About > Third-party notices opens.
3. Tag the merged commit and push the tag: `git tag vX.Y.Z`, then `git push origin vX.Y.Z`.
   The workflow fails if the tag and the `Cargo.toml` version differ, or if `CHANGELOG.md`
   has no section for the version. A version with a
   suffix, such as `0.3.0-rc.1`, is published as a pre-release, on GitHub only.
4. The `itch` job then pushes the build to the `windows` channel of
   <https://vangroan.itch.io/imgconv>. It needs the `BUTLER_API_KEY` secret in the `itch`
   GitHub environment. If only this job fails, fix the cause and re-run it.

Never move or reuse a release tag; fix a bad release with a new patch version.

To build the executables locally, run `cargo build --release --locked`. The zip also holds
`license.html`, `LICENSE-MIT`, `LICENSE-APACHE` and `license-rust.html`, which is the Rust
toolchain's own `share/doc/rust/COPYRIGHT-library.html` (`cargo about` doesn't cover the
standard library).

## Conventions

- Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`
  before committing; all must pass. CI (`.github/workflows/ci.yml`, Ubuntu and Windows)
  runs them on every PR and on pushes to `main`.
- Unit tests live in `#[cfg(test)] mod tests` at the bottom of each module. Code that needs
  a display, such as the eframe window, is not tested; pure helpers in `gui.rs` still are.
- Every PR with a user-facing change adds a line under `Unreleased` in `CHANGELOG.md`, written
  for users and kept on one line.
- Keep `Cargo.lock` committed; CI builds with `--locked`.
- Add dependencies with `cargo add` only when needed. A new dependency's licence must be in
  `about.toml`'s `accepted` list.
- Keep conversion logic independent of the GUI/CLI so both front ends share it.
- Licensed `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`).

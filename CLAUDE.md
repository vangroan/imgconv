# imgconv

GUI and CLI app that converts image files between formats.

## Stack

- Rust (edition 2024, stable toolchain), built with Cargo.
- Image decoding/encoding: `image`, plus `gif` and `png` for animations.
- GUI: `eframe` (egui); native file and message dialogs: `rfd`.
- CLI: hand-written argument parsing in `src/cli.rs` (no parser crate).
- Format: `rustfmt`. Lint: `clippy`.

## Layout

- `src/lib.rs` — library crate exposing the `cli`, `convert` and `gui` modules.
- `src/convert.rs` — conversion logic, shared by both front ends.
- `src/cli.rs` — CLI entry point; `--gui` launches the GUI.
- `src/gui.rs` — eframe app.
- `src/main.rs` — `imgconv` binary (CLI).
- `src/bin/imgconv-gui.rs` — `imgconv-gui` binary (GUI, no console window on Windows).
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
cargo about generate about.hbs -o license.html
```

## Conventions

- Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`
  before committing; all must pass. CI (`.github/workflows/ci.yml`, Ubuntu and Windows)
  runs them on every PR and on pushes to `main`.
- Unit tests live in `#[cfg(test)] mod tests` at the bottom of each module. Code that needs
  a display, such as the eframe window, is not tested; pure helpers in `gui.rs` still are.
- Keep `Cargo.lock` committed; CI builds with `--locked`.
- Add dependencies with `cargo add` only when needed. A new dependency's licence must be in
  `about.toml`'s `accepted` list.
- Keep conversion logic independent of the GUI/CLI so both front ends share it.
- Licensed `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`).

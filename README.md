# imgconv

Convert image files between formats, via a GUI or CLI.

## Usage

```sh
cargo run                      # CLI
cargo run -- --gui             # GUI
cargo run --bin imgconv-gui    # GUI (no console window on Windows)
```

## Development

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

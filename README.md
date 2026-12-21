# imgconv

Convert image files between formats, via a GUI or CLI.

## Usage

```sh
imgconv photo.png --to webp            # write photo.webp next to photo.png
imgconv photo.png -o out/thumb.jpg     # take the format from the extension
imgconv *.bmp --to png -o converted/   # convert several files into a folder
imgconv --list-formats                 # the formats imgconv can write
imgconv --gui                          # open the GUI
```

`imgconv` never overwrites a file unless you pass `--force`. It warns on stderr
when the target format can't keep an animation or transparency. It exits with 0
if every file converted, 1 if any failed, and 2 for a usage error. Run
`imgconv --help` for every option.

From a checkout, run it with Cargo:

```sh
cargo run -- photo.png --to webp   # CLI
cargo run -- --gui                 # GUI
cargo run --bin imgconv-gui        # GUI (no console window on Windows)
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

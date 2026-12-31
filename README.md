# imgconv

`imgconv` is a small, free tool that turns your images into other formats.
Got a WebP you need as a PNG, or a folder of BMPs you'd like as JPEGs?
`imgconv` handles it in a few clicks or one command.

- **Lots of formats**: PNG, JPEG, WebP, AVIF, GIF, BMP, TIFF, Windows icon (ICO),
  QOI, TGA and PPM.
- **Keeps your animations**: animated GIFs, PNGs and WebPs stay animated when you
  convert them to GIF or PNG.
- **Simple window**: drag an image onto it, see a preview, pick a format and save.
- **Command line too**: convert one file or a whole batch from a terminal or script.
- **Careful with your files**: it never overwrites anything unless you ask it to,
  and it tells you when a format can't keep transparency or animation.

Download it from [itch.io](https://vangroan.itch.io/imgconv) or the [releases](https://github.com/vangroan/imgconv/releases) page.

## Usage

```sh
imgconv photo.png --to webp            # write photo.webp next to photo.png
imgconv photo.png -o out/thumb.jpg     # take the format from the extension
imgconv *.bmp --to png -o converted/   # convert several files into a folder
imgconv logo.png --to gif --alpha-threshold 64   # keep more of the soft edges
imgconv --list-formats                 # the formats imgconv can write
imgconv --gui                          # open the GUI
```

`imgconv` never overwrites a file unless you pass `--force`. It warns on stderr
when the target format can't keep an animation or transparency. It exits with 0
if every file converted, 1 if any failed, and 2 for a usage error. Run
`imgconv --help` for every option.

GIF has no partial transparency, so pixels with an alpha below a threshold become
fully transparent and the rest fully opaque. The threshold is 128 unless you pass
`--alpha-threshold` (1 to 255). The GUI shows a slider for it, with a live preview,
when you convert an image with partly transparent pixels to GIF.

From a checkout, run it with Cargo:

```sh
cargo run -- photo.png --to webp   # CLI
cargo run -- --gui                 # GUI
cargo run --bin imgconv-gui        # GUI (no console window on Windows)
```

## Supported Output Formats

```
FORMAT        EXTENSION  TRANSPARENCY  ANIMATION
PNG           png        yes           yes
JPEG          jpg        no            no
WebP          webp       yes           no
AVIF          avif       yes           no
GIF           gif        yes           yes
BMP           bmp        no            no
TIFF          tiff       yes           no
Windows icon  ico        yes           no
QOI           qoi        yes           no
TGA           tga        yes           no
PPM           ppm        no            no
```

## Development

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

## Security

To report a security problem privately, see [SECURITY.md](SECURITY.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

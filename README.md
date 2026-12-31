# imgconv

`imgconv` is a small, free tool that turns your images into other formats.
Got a WebP you need as a PNG, or a folder of BMPs you'd like as JPEGs?
`imgconv` handles it in a few clicks or one command.

![The imgconv window with a picture of mountains, converted from PNG to JPEG](screenshots/screenshot.png)

- **Lots of formats**: PNG, JPEG, WebP, AVIF, GIF, BMP, TIFF, Windows icon (ICO),
  QOI, TGA and PPM.
- **Keeps your animations**: animated GIFs, PNGs and WebPs stay animated when you
  convert them to GIF or PNG.
- **Simple window**: drag an image onto it, see a preview, pick a format and save.
- **Command line too**: convert one file or a whole batch from a terminal or script.
- **Careful with your files**: it never overwrites anything unless you ask it to,
  and it tells you when a format can't keep transparency or animation.

## Download

Get the latest zip from [GitHub Releases](https://github.com/vangroan/imgconv/releases/latest).
Older versions are on the [releases page](https://github.com/vangroan/imgconv/releases).

You need 64-bit Windows 10 or 11. There is nothing to install: unzip the folder and run

- `imgconv-gui.exe` for the window, or
- `imgconv.exe` from a terminal for the command line.

### If Windows warns you

The programs aren't signed, so Windows SmartScreen may say "Windows protected your PC" the
first time you run one. If you downloaded it from the page above, click **More info**, then
**Run anyway**.

## Usage

```sh
imgconv photo.png --to webp            # write photo.webp next to photo.png
imgconv photo.png -o out/thumb.jpg     # take the format from the extension
imgconv a.bmp b.bmp --to png -o converted/       # convert several files into a folder
imgconv logo.png --to gif --alpha-threshold 64   # keep more of the soft edges
imgconv --list-formats                 # the formats imgconv can write
imgconv --gui                          # open the GUI
```

To convert every BMP in a folder from PowerShell, use `Get-Item`, because Windows doesn't
expand `*.bmp` for programs:

```powershell
imgconv (Get-Item *.bmp) --to png -o converted/
```

`imgconv` never overwrites a file unless you pass `--force`. It warns on stderr
when the target format can't keep an animation or transparency. It exits with 0
if every file converted, 1 if any failed, and 2 for a usage error. Run
`imgconv --help` for every option.

GIF has no partial transparency, so pixels with an alpha below a threshold become
fully transparent and the rest fully opaque. The threshold is 128 unless you pass
`--alpha-threshold` (1 to 255). The GUI shows a slider for it, with a live preview,
when you convert an image with partly transparent pixels to GIF.

## Supported formats

`imgconv` opens every format in the table below except AVIF, and also HDR, OpenEXR, DDS and
farbfeld. It can write:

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

Known limits:

- AVIF files can be written but not opened.
- Animations are kept only when converting to GIF or PNG. Other formats get a still image.
- Files with several pages, such as scanned TIFFs, convert the first page only
  ([#15](https://github.com/vangroan/imgconv/issues/15)).
- WebP files are always lossless, so photos can come out larger than you expect.

## Problems and ideas

Found a bug or missing a feature? [Open an issue](https://github.com/vangroan/imgconv/issues).
For a bug, include the version (`imgconv --version`, or **About** in the window), what you did
and what happened. A sample image helps.

To report a security problem privately, see [SECURITY.md](SECURITY.md).

## Run from source

Install [Rust](https://rustup.rs/), clone this repository, and run it with Cargo:

```sh
cargo run -- photo.png --to webp   # CLI
cargo run -- --gui                 # GUI
cargo run --bin imgconv-gui        # GUI (no console window on Windows)
```

## Development

Run these before you commit. CI runs the same checks.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## Credits

`imgconv` is built on open-source libraries, mainly [image](https://github.com/image-rs/image)
for the formats and [egui](https://github.com/emilk/egui) for the window. Each download
includes the full list with licences: open `license.html`, or **About > Third-party notices**
in the window.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

# Changelog

Notable changes to imgconv, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

<!--
The release workflow uses a version's section as the text of its GitHub release.
Keep each entry on one line: GitHub shows line breaks in release text.
-->

## [Unreleased]

### Added

- Download imgconv from [itch.io](https://vangroan.itch.io/imgconv), or install it with the itch.io app to get updates.

## [0.2.0] - 2026-12-31

The first public release, for 64-bit Windows 10 and 11. Earlier versions, written in Python, were never released.

### Added

- Convert images to PNG, JPEG, WebP, AVIF, GIF, BMP, TIFF, Windows icon (ICO), QOI, TGA and PPM.
- Animated GIF, PNG and WebP files stay animated when converted to GIF or PNG, with the same timing and number of plays.
- `imgconv-gui.exe`: drop an image on the window or open one, see a preview, pick a format and save.
- `imgconv.exe`: convert one file or many from a terminal or script, with wildcards such as `*.bmp`. It never overwrites a file unless you pass `--force`.
- Warnings when the chosen format can't keep an animation. The command line also warns when transparency is lost.
- A transparency threshold for GIF, which has no partial transparency: `--alpha-threshold` on the command line, or a slider with a live preview in the window.
- An About dialog with the version and the third-party licences.

[Unreleased]: https://github.com/vangroan/imgconv/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/vangroan/imgconv/releases/tag/v0.2.0

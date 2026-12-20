"""Tests for imgconv.convert."""

from pathlib import Path

import pytest
from PIL import Image, UnidentifiedImageError

from imgconv import convert as cv
from imgconv.convert import Format, convert, load_image, supported_formats, target_formats

FRAME_COLORS = ((255, 0, 0), (0, 255, 0), (0, 0, 255))
FRAME_DURATIONS = [100, 200, 300]

# Formats Pillow can write but not read back.
WRITE_ONLY = frozenset({"PDF"})


def make_frames(size: tuple[int, int] = (8, 8)) -> list[Image.Image]:
    return [Image.new("RGB", size, color) for color in FRAME_COLORS]


def fmt(name: str) -> Format:
    return next(f for f in supported_formats() if f.name == name)


def save_gif(path: Path, frames: list[Image.Image], loop: int | None = None) -> Path:
    """Save an animated GIF; ``loop=None`` writes no loop count (plays once)."""
    frames[0].save(
        path, save_all=True, append_images=frames[1:], duration=FRAME_DURATIONS, loop=loop
    )
    return path


def pixel(image: Image.Image, xy: tuple[int, int], mode: str = "RGBA") -> tuple[int, ...]:
    value = image.convert(mode).getpixel(xy)
    assert isinstance(value, tuple)
    return tuple(int(channel) for channel in value)


def frame_count(path: Path) -> int:
    with Image.open(path) as image:
        return getattr(image, "n_frames", 1)


@pytest.fixture
def rgba_image() -> Image.Image:
    """An 8x8 image: left half opaque red, right half fully transparent."""
    image = Image.new("RGBA", (8, 8), (0, 0, 0, 0))
    image.paste((255, 0, 0, 255), (0, 0, 4, 8))
    return image


@pytest.fixture
def animated_gif(tmp_path: Path) -> Image.Image:
    """A loaded three-frame GIF that plays three times (loop=2)."""
    return load_image(save_gif(tmp_path / "anim.gif", make_frames(), loop=2))


# --- format lists --------------------------------------------------------------------


def test_supported_formats_are_writable() -> None:
    formats = supported_formats()
    assert formats
    assert all(f.name in Image.SAVE for f in formats)
    assert {"PNG", "JPEG"} <= {f.name for f in formats}


def test_supported_formats_keep_display_order() -> None:
    order = [f.name for f in cv._CANDIDATES]
    names = [f.name for f in supported_formats()]
    assert names == sorted(names, key=order.index)


def test_target_formats_exclude_source() -> None:
    names = [f.name for f in target_formats("PNG")]
    assert "PNG" not in names
    assert len(names) == len(supported_formats()) - 1


def test_target_formats_without_source_lists_everything() -> None:
    assert target_formats(None) == supported_formats()


# --- loading -------------------------------------------------------------------------


def test_load_image_does_not_keep_file_open(tmp_path: Path, rgba_image: Image.Image) -> None:
    path = tmp_path / "still.png"
    rgba_image.save(path)
    image = load_image(path)
    path.unlink()  # fails on Windows if the file is still open
    assert image.format == "PNG"
    assert image.size == (8, 8)


def test_load_image_animated_frames_readable_after_file_removed(tmp_path: Path) -> None:
    path = save_gif(tmp_path / "anim.gif", make_frames())
    image = load_image(path)
    path.unlink()
    image.seek(2)
    assert image.convert("RGB").getpixel((0, 0)) == FRAME_COLORS[2]


def test_load_image_rejects_non_image(tmp_path: Path) -> None:
    path = tmp_path / "notes.txt"
    path.write_text("not an image")
    with pytest.raises(UnidentifiedImageError):
        load_image(path)


def test_load_image_missing_file(tmp_path: Path) -> None:
    with pytest.raises(FileNotFoundError):
        load_image(tmp_path / "missing.png")


# --- mode helpers --------------------------------------------------------------------


@pytest.mark.parametrize(
    ("mode", "expected"),
    [("RGBA", True), ("LA", True), ("PA", True), ("RGB", False), ("L", False), ("P", False)],
)
def test_has_alpha_by_mode(mode: str, expected: bool) -> None:
    assert cv._has_alpha(Image.new(mode, (1, 1))) is expected


def test_has_alpha_with_transparency_key() -> None:
    image = Image.new("P", (1, 1))
    image.info["transparency"] = 0
    assert cv._has_alpha(image)


def test_flatten_composites_onto_white(rgba_image: Image.Image) -> None:
    flat = cv._flatten(rgba_image)
    assert flat.mode == "RGB"
    assert flat.getpixel((0, 0)) == (255, 0, 0)
    assert flat.getpixel((7, 0)) == (255, 255, 255)


def test_flatten_custom_background(rgba_image: Image.Image) -> None:
    assert cv._flatten(rgba_image, (0, 0, 0)).getpixel((7, 0)) == (0, 0, 0)


def test_fallback_frame_keeps_alpha_when_format_allows(rgba_image: Image.Image) -> None:
    assert cv._fallback_frame(rgba_image, fmt("PNG")).mode == "RGBA"


def test_fallback_frame_flattens_alpha_for_opaque_format(rgba_image: Image.Image) -> None:
    out = cv._fallback_frame(rgba_image, fmt("JPEG"))
    assert out.mode == "RGB"
    assert out.getpixel((7, 0)) == (255, 255, 255)


@pytest.mark.parametrize("name", ["PNG", "JPEG"])
def test_fallback_frame_opaque_image_becomes_rgb(name: str) -> None:
    assert cv._fallback_frame(Image.new("CMYK", (1, 1)), fmt(name)).mode == "RGB"


# --- animation helpers ---------------------------------------------------------------


def test_animation_frames_of_still_image(rgba_image: Image.Image) -> None:
    assert cv._animation_frames(rgba_image) == []


def test_animation_frames_copies_every_frame(animated_gif: Image.Image) -> None:
    animated_gif.seek(1)
    frames = cv._animation_frames(animated_gif)
    assert [f.convert("RGB").getpixel((0, 0)) for f in frames] == list(FRAME_COLORS)
    assert [f.info["duration"] for f in frames] == FRAME_DURATIONS
    assert animated_gif.tell() == 1  # left on the frame it was on


def test_animation_frames_ignores_multipage_tiff(tmp_path: Path) -> None:
    path = tmp_path / "pages.tiff"
    frames = make_frames()
    frames[0].save(path, save_all=True, append_images=frames[1:])
    image = load_image(path)
    assert getattr(image, "n_frames", 1) == 3
    assert cv._animation_frames(image) == []


def test_animation_frames_skips_apng_default_image(tmp_path: Path) -> None:
    path = tmp_path / "anim.png"
    default, *animation = [Image.new("RGB", (8, 8), (9, 9, 9)), *make_frames()]
    default.save(
        path,
        save_all=True,
        append_images=animation,
        default_image=True,
        duration=[0, *FRAME_DURATIONS],
    )
    frames = cv._animation_frames(load_image(path))
    assert [f.convert("RGB").getpixel((0, 0)) for f in frames] == list(FRAME_COLORS)


@pytest.mark.parametrize(
    ("image_format", "loop", "plays"),
    [
        ("GIF", None, 1),
        ("GIF", 0, 0),
        ("GIF", 2, 3),
        ("PNG", None, 0),
        ("PNG", 0, 0),
        ("PNG", 3, 3),
        ("WEBP", 1, 1),
    ],
)
def test_plays(image_format: str, loop: int | None, plays: int) -> None:
    image = Image.new("RGB", (1, 1))
    image.format = image_format
    if loop is not None:
        image.info["loop"] = loop
    assert cv._plays(image) == plays


@pytest.mark.parametrize(
    ("name", "plays", "options"),
    [
        ("TIFF", 3, {}),
        ("GIF", 1, {}),
        ("GIF", 0, {"loop": 0}),
        ("GIF", 3, {"loop": 2}),
        ("PNG", 0, {"loop": 0}),
        ("PNG", 3, {"loop": 3}),
        ("WEBP", 100_000, {"loop": cv._MAX_LOOP}),
    ],
)
def test_loop_options(name: str, plays: int, options: dict[str, int]) -> None:
    assert cv._loop_options(plays, fmt(name)) == options


# --- convert: still images -----------------------------------------------------------


@pytest.mark.parametrize("target", supported_formats(), ids=lambda f: f.name)
def test_convert_rgba_to_every_format(
    tmp_path: Path, rgba_image: Image.Image, target: Format
) -> None:
    dest = tmp_path / f"out{target.extension}"
    convert(rgba_image, dest, target)
    assert dest.stat().st_size > 0
    if target.name in WRITE_ONLY:
        return
    with Image.open(dest) as out:
        assert out.format == target.name
        assert out.size == rgba_image.size


@pytest.mark.parametrize("mode", ["1", "L", "LA", "P", "RGB", "CMYK", "I;16"])
def test_convert_various_modes_to_jpeg(tmp_path: Path, mode: str) -> None:
    dest = tmp_path / "out.jpg"
    convert(Image.new(mode, (4, 4)), dest, fmt("JPEG"))
    with Image.open(dest) as out:
        assert out.format == "JPEG"


def test_convert_to_jpeg_flattens_transparency_onto_white(
    tmp_path: Path, rgba_image: Image.Image
) -> None:
    dest = tmp_path / "out.jpg"
    convert(rgba_image, dest, fmt("JPEG"))
    with Image.open(dest) as out:
        assert min(pixel(out, (7, 0), "RGB")) > 240  # white, give or take JPEG artefacts


def test_convert_to_png_keeps_transparency(tmp_path: Path, rgba_image: Image.Image) -> None:
    dest = tmp_path / "out.png"
    convert(rgba_image, dest, fmt("PNG"))
    with Image.open(dest) as out:
        assert pixel(out, (7, 0))[3] == 0
        assert pixel(out, (0, 0)) == (255, 0, 0, 255)


def test_convert_still_raises_when_both_saves_fail(
    tmp_path: Path, rgba_image: Image.Image, monkeypatch: pytest.MonkeyPatch
) -> None:

    def fail(*_args: object, **_kwargs: object) -> None:
        raise OSError("disk full")

    monkeypatch.setattr(Image.Image, "save", fail)
    with pytest.raises(OSError, match="disk full"):
        convert(rgba_image, tmp_path / "out.png", fmt("PNG"))


# --- convert: animations -------------------------------------------------------------


@pytest.mark.parametrize("name", ["PNG", "WEBP", "GIF", "TIFF", "AVIF"])
def test_convert_animation_keeps_frames(
    tmp_path: Path, animated_gif: Image.Image, name: str
) -> None:
    target = fmt(name)
    dest = tmp_path / f"out{target.extension}"
    convert(animated_gif, dest, target)
    assert frame_count(dest) == 3


@pytest.mark.parametrize("name", ["PNG", "WEBP"])
def test_convert_animation_keeps_timing_and_plays(
    tmp_path: Path, animated_gif: Image.Image, name: str
) -> None:
    target = fmt(name)
    dest = tmp_path / f"out{target.extension}"
    convert(animated_gif, dest, target)
    with Image.open(dest) as out:
        durations = []
        for index in range(getattr(out, "n_frames", 1)):
            out.seek(index)
            out.load()  # the WebP reader sets the duration on load
            durations.append(out.info["duration"])
        assert durations == FRAME_DURATIONS
        assert out.info["loop"] == 3


@pytest.mark.parametrize(("loop", "expected"), [(None, None), (0, 0), (2, 2)])
def test_convert_gif_to_gif_keeps_plays(tmp_path: Path, loop: int | None, expected: int) -> None:
    source = load_image(save_gif(tmp_path / "in.gif", make_frames(), loop))
    dest = tmp_path / "out.gif"
    convert(source, dest, fmt("GIF"))
    with Image.open(dest) as out:
        assert out.info.get("loop") == expected


def test_convert_animation_to_still_format(tmp_path: Path, animated_gif: Image.Image) -> None:
    dest = tmp_path / "out.jpg"
    convert(animated_gif, dest, fmt("JPEG"))
    assert frame_count(dest) == 1


def test_convert_animation_with_mixed_frame_sizes_writes_one_frame(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, animated_gif: Image.Image
) -> None:
    frames = make_frames()
    frames[1] = frames[1].resize((4, 4))
    monkeypatch.setattr(cv, "_animation_frames", lambda _image: frames)
    dest = tmp_path / "out.png"
    convert(animated_gif, dest, fmt("PNG"))
    assert frame_count(dest) == 1


def test_convert_animation_leaves_current_frame(tmp_path: Path, animated_gif: Image.Image) -> None:
    animated_gif.seek(2)
    convert(animated_gif, tmp_path / "out.webp", fmt("WEBP"))
    assert animated_gif.tell() == 2


def test_convert_animation_falls_back_when_mode_rejected(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, animated_gif: Image.Image
) -> None:
    # PNG cannot store CMYK, so the first save fails and frames are converted to RGB.
    frames = [frame.convert("CMYK") for frame in make_frames()]
    for frame, duration in zip(frames, FRAME_DURATIONS, strict=True):
        frame.info["duration"] = duration
    monkeypatch.setattr(cv, "_animation_frames", lambda _image: frames)
    dest = tmp_path / "out.png"
    convert(animated_gif, dest, fmt("PNG"))
    assert frame_count(dest) == 3
    with Image.open(dest) as out:
        assert out.mode in ("RGB", "RGBA", "P")

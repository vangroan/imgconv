"""Image format conversion, shared by the GUI and CLI front ends."""

from dataclasses import dataclass
from io import BytesIO
from pathlib import Path

from PIL import Image


@dataclass(frozen=True)
class Format:
    """A target image format Pillow can write."""

    name: str  # Pillow format identifier, e.g. "JPEG"
    label: str  # human-readable name
    extension: str  # preferred file extension, including the dot
    alpha: bool  # whether the format can store transparency
    animated: bool = False  # whether Pillow can write multiple frames


# Candidate targets in display order; filtered by what this Pillow build can write.
_CANDIDATES: tuple[Format, ...] = (
    Format("PNG", "PNG", ".png", alpha=True, animated=True),
    Format("JPEG", "JPEG", ".jpg", alpha=False),
    Format("WEBP", "WebP", ".webp", alpha=True, animated=True),
    Format("AVIF", "AVIF", ".avif", alpha=True, animated=True),
    Format("GIF", "GIF", ".gif", alpha=True, animated=True),
    Format("BMP", "BMP", ".bmp", alpha=False),
    Format("TIFF", "TIFF", ".tiff", alpha=True, animated=True),
    Format("ICO", "Windows icon", ".ico", alpha=True),
    Format("JPEG2000", "JPEG 2000", ".jp2", alpha=True),
    Format("QOI", "QOI", ".qoi", alpha=True),
    Format("TGA", "TGA", ".tga", alpha=True),
    Format("PPM", "PPM", ".ppm", alpha=False),
    Format("PCX", "PCX", ".pcx", alpha=False),
    Format("PDF", "PDF", ".pdf", alpha=False),
)


def supported_formats() -> list[Format]:
    """Return every target format this Pillow build can write."""
    Image.init()
    return [f for f in _CANDIDATES if f.name in Image.SAVE]


def target_formats(source_format: str | None) -> list[Format]:
    """Return the formats an image in ``source_format`` can be converted to.

    The source's own format is excluded, since converting to it is a no-op.
    """
    return [f for f in supported_formats() if f.name != source_format]


def load_image(path: Path) -> Image.Image:
    """Open an image and read its pixel data fully, so the file is not kept open.

    The file's bytes are held in memory, so the frames of an animated image can
    still be read after the file is closed.

    Raises ``PIL.UnidentifiedImageError`` if the file is not a readable image.
    """
    image = Image.open(BytesIO(path.read_bytes()))
    image.load()
    return image


def _has_alpha(image: Image.Image) -> bool:
    return image.mode in ("RGBA", "LA", "PA", "RGBa", "La") or "transparency" in image.info


def _flatten(image: Image.Image, background: tuple[int, int, int] = (255, 255, 255)) -> Image.Image:
    """Composite an image onto a solid background, returning an RGB image."""
    rgba = image.convert("RGBA")
    flat = Image.new("RGB", rgba.size, background)
    flat.paste(rgba, mask=rgba.getchannel("A"))
    return flat


def _fallback_frame(image: Image.Image, fmt: Format) -> Image.Image:
    """Convert one frame to a mode ``fmt`` is sure to accept."""
    if fmt.alpha and _has_alpha(image):
        return image.convert("RGBA")
    return _flatten(image) if _has_alpha(image) else image.convert("RGB")


# Source formats whose extra frames are not animation frames.
_NOT_ANIMATIONS = frozenset({"MPO", "TIFF"})

# The largest loop count libwebp accepts.
_MAX_LOOP = 65535


def _animation_frames(image: Image.Image) -> list[Image.Image]:
    """Copy out the frames of an animated image, leaving its current frame as it was.

    Returns an empty list for still images and for multi-frame files that are not
    animations: MPO (a camera JPEG plus its embedded preview) and TIFF (pages of a
    document or an image stack, with no timing). An APNG's static default image is
    not part of its animation, so it is skipped. Reading stops at the first frame
    that cannot be decoded, e.g. in a truncated file.
    """
    if image.format in _NOT_ANIMATIONS:
        return []
    frames: list[Image.Image] = []
    current = image.tell()
    try:
        if not getattr(image, "is_animated", False):
            return []
        # Some formats number their frames from 1 (PSD: frame 0 is not a layer).
        index = getattr(image, "_min_frame", 0)
        if image.info.get("default_image"):
            index += 1
        while True:
            image.seek(index)
            frames.append(image.copy())  # copy() loads the frame and keeps its info
            index += 1
    except EOFError, OSError:
        pass  # past the last frame, or a damaged one
    finally:
        # Seek only if needed: a PSD without layers can't seek to its own frame.
        if image.tell() != current:
            image.seek(current)
    return frames


def _plays(image: Image.Image) -> int:
    """Return how many times the animation plays in total; 0 means forever."""
    loop = image.info.get("loop")
    if image.format == "GIF":
        # GIF stores extra repeats, and a GIF without a loop count plays once.
        if loop is None:
            return 1
        return 0 if loop == 0 else int(loop) + 1
    return 0 if loop is None else int(loop)


def _loop_options(plays: int, fmt: Format) -> dict[str, int]:
    """Return the ``loop`` save option that makes ``fmt`` play ``plays`` times."""
    if fmt.name == "TIFF":
        return {}  # TIFF has no loop count
    if fmt.name == "GIF":
        if plays == 1:
            return {}  # no loop count: play once
        return {"loop": 0 if plays == 0 else plays - 1}
    return {"loop": min(plays, _MAX_LOOP)}  # past the limit, WebP fails to save


def _save_still(image: Image.Image, dest: Path, fmt: Format) -> None:
    """Save the current frame, converting its mode if ``fmt`` rejects it.

    The converted copy is also used when the writer can't seek the source's frames
    (the AVIF writer walks every frame, and a PSD without layers has none).
    """
    try:
        image.save(dest, format=fmt.name)
        return
    except OSError, ValueError, EOFError:
        dest.unlink(missing_ok=True)  # discard any partially written file
    _fallback_frame(image, fmt).save(dest, format=fmt.name)


def convert(image: Image.Image, dest: Path, fmt: Format) -> None:
    """Write ``image`` to ``dest`` in format ``fmt``.

    The image is saved in its own mode if the format accepts it. Otherwise it is
    converted to RGBA (formats with transparency) or flattened onto white (formats
    without), and saved again.

    If the image is an animation and ``fmt`` can store one, every frame is written,
    keeping per-frame durations and the number of plays. Otherwise, or if the
    frames differ in size, only the first frame is written. ``image`` is left on
    the frame it was on.
    """
    frames = _animation_frames(image) if fmt.animated else []
    if len(frames) < 2 or len({frame.size for frame in frames}) > 1:
        _save_still(image, dest, fmt)
        return

    # Not every format's writer reads timing from the frames themselves, so pass
    # durations and the loop count explicitly.
    durations = [int(frame.info.get("duration", 0)) for frame in frames]
    for frame in frames:
        frame.info.pop("loop", None)  # the GIF writer would fall back to it
    loop = _loop_options(_plays(image), fmt)
    try:
        frames[0].save(
            dest,
            format=fmt.name,
            save_all=True,
            append_images=frames[1:],
            duration=durations,
            **loop,
        )
        return
    except OSError, ValueError:
        dest.unlink(missing_ok=True)

    frames = [_fallback_frame(frame, fmt) for frame in frames]
    frames[0].save(
        dest, format=fmt.name, save_all=True, append_images=frames[1:], duration=durations, **loop
    )

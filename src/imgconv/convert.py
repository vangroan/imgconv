"""Image format conversion, shared by the GUI and CLI front ends."""

from dataclasses import dataclass
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageSequence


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


def _durations(image: Image.Image) -> list[int]:
    """Return each frame's display time in milliseconds, leaving frame 0 current."""
    durations = []
    for frame in ImageSequence.Iterator(image):
        frame.load()  # some decoders only set "duration" once a frame is loaded
        durations.append(int(frame.info.get("duration", 0)))
    image.seek(0)
    return durations


def convert(image: Image.Image, dest: Path, fmt: Format) -> None:
    """Write ``image`` to ``dest`` in format ``fmt``.

    The image is saved in its own mode if the format accepts it. Otherwise it is
    converted to RGBA (formats with transparency) or flattened onto white (formats
    without), and saved again.

    If the image has several frames and ``fmt`` can store animations, every frame
    is written, keeping per-frame durations and the loop count. Otherwise only the
    current frame is written.
    """
    if not (fmt.animated and getattr(image, "n_frames", 1) > 1):
        try:
            image.save(dest, format=fmt.name)
            return
        except OSError, ValueError:
            dest.unlink(missing_ok=True)  # discard any partially written file
        _fallback_frame(image, fmt).save(dest, format=fmt.name)
        return

    # Not every format's writer reads timing from the frames themselves, so pass
    # durations and the loop count explicitly.
    options: dict[str, object] = {"save_all": True, "duration": _durations(image)}
    if "loop" in image.info:
        options["loop"] = image.info["loop"]
    try:
        image.save(dest, format=fmt.name, **options)
        return
    except OSError, ValueError:
        dest.unlink(missing_ok=True)

    frames = [_fallback_frame(frame, fmt) for frame in ImageSequence.Iterator(image)]
    image.seek(0)
    frames[0].save(dest, format=fmt.name, append_images=frames[1:], **options)

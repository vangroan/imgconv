"""Image format conversion, shared by the GUI and CLI front ends."""

from dataclasses import dataclass
from pathlib import Path

from PIL import Image


@dataclass(frozen=True)
class Format:
    """A target image format Pillow can write."""

    name: str  # Pillow format identifier, e.g. "JPEG"
    label: str  # human-readable name
    extension: str  # preferred file extension, including the dot
    alpha: bool  # whether the format can store transparency


# Candidate targets in display order; filtered by what this Pillow build can write.
_CANDIDATES: tuple[Format, ...] = (
    Format("PNG", "PNG", ".png", alpha=True),
    Format("JPEG", "JPEG", ".jpg", alpha=False),
    Format("WEBP", "WebP", ".webp", alpha=True),
    Format("AVIF", "AVIF", ".avif", alpha=True),
    Format("GIF", "GIF", ".gif", alpha=True),
    Format("BMP", "BMP", ".bmp", alpha=False),
    Format("TIFF", "TIFF", ".tiff", alpha=True),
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

    Raises ``PIL.UnidentifiedImageError`` if the file is not a readable image.
    """
    with Image.open(path) as image:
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


def convert(image: Image.Image, dest: Path, fmt: Format) -> None:
    """Write ``image`` to ``dest`` in format ``fmt``.

    The image is saved in its own mode if the format accepts it. Otherwise it is
    converted to RGBA (formats with transparency) or flattened onto white (formats
    without), and saved again.
    """
    try:
        image.save(dest, format=fmt.name)
        return
    except OSError, ValueError:
        dest.unlink(missing_ok=True)  # discard any partially written file

    if fmt.alpha and _has_alpha(image):
        fallback = image.convert("RGBA")
    else:
        fallback = _flatten(image) if _has_alpha(image) else image.convert("RGB")
    fallback.save(dest, format=fmt.name)

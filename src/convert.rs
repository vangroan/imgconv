//! Image format conversion, shared by the GUI and CLI front ends.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

use color_quant::NeuQuant;
use image::codecs::avif::AvifEncoder;
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::pnm::{PnmEncoder, PnmSubtype, SampleEncoding};
use image::codecs::webp::WebPDecoder;
use image::error::{EncodingError, ImageFormatHint, ParameterError, ParameterErrorKind};
use image::imageops::FilterType;
use image::metadata::LoopCount;
use image::{
    AnimationDecoder, Delay, DynamicImage, Frame, ImageError, ImageFormat, ImageReader,
    ImageResult, RgbImage, Rgba, RgbaImage,
};

/// The alpha threshold to use unless the user picks another; see [`encode`].
pub const DEFAULT_ALPHA_THRESHOLD: u8 = 128;

/// A target image format the `image` crate can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    /// The `image` crate's identifier for the format.
    pub format: ImageFormat,
    /// Human-readable name.
    pub label: &'static str,
    /// Preferred file extension, without the dot.
    pub extension: &'static str,
    /// Whether the format can store transparency.
    pub alpha: bool,
    /// Whether this module can write an animation in the format.
    pub animated: bool,
}

impl Format {
    const fn new(
        format: ImageFormat,
        label: &'static str,
        extension: &'static str,
        alpha: bool,
        animated: bool,
    ) -> Self {
        Self {
            format,
            label,
            extension,
            alpha,
            animated,
        }
    }

    /// Whether the format's pixels are either fully transparent or fully opaque, so
    /// that writing it applies the alpha threshold.
    pub fn binary_alpha(&self) -> bool {
        self.format == ImageFormat::Gif
    }
}

/// Every target format, in display order.
pub const FORMATS: &[Format] = &[
    Format::new(ImageFormat::Png, "PNG", "png", true, true),
    Format::new(ImageFormat::Jpeg, "JPEG", "jpg", false, false),
    Format::new(ImageFormat::WebP, "WebP", "webp", true, false),
    Format::new(ImageFormat::Avif, "AVIF", "avif", true, false),
    Format::new(ImageFormat::Gif, "GIF", "gif", true, true),
    Format::new(ImageFormat::Bmp, "BMP", "bmp", false, false),
    Format::new(ImageFormat::Tiff, "TIFF", "tiff", true, false),
    Format::new(ImageFormat::Ico, "Windows icon", "ico", true, false),
    Format::new(ImageFormat::Qoi, "QOI", "qoi", true, false),
    Format::new(ImageFormat::Tga, "TGA", "tga", true, false),
    Format::new(ImageFormat::Pnm, "PPM", "ppm", false, false),
];

/// Return the formats an image in `source` format can be converted to.
///
/// The source's own format is excluded, since converting to it is a no-op.
pub fn target_formats(source: Option<ImageFormat>) -> Vec<Format> {
    FORMATS
        .iter()
        .copied()
        .filter(|f| Some(f.format) != source)
        .collect()
}

/// A human-readable name for a source format, e.g. for display.
pub fn format_name(format: Option<ImageFormat>) -> String {
    match format {
        None => "unknown".to_owned(),
        Some(format) => FORMATS.iter().find(|f| f.format == format).map_or_else(
            || format!("{format:?}").to_uppercase(),
            |f| f.label.to_owned(),
        ),
    }
}

/// Find a target format by file extension or name, ignoring case, e.g. `jpg`,
/// `jpeg`, `TIF` or `qoi`.
pub fn find_format(name: &str) -> Option<Format> {
    let by_extension = ImageFormat::from_extension(name)
        .and_then(|format| FORMATS.iter().find(|f| f.format == format));
    by_extension
        .or_else(|| FORMATS.iter().find(|f| f.label.eq_ignore_ascii_case(name)))
        .copied()
}

/// The target format for a file name's extension, if it is one this module writes.
pub fn format_for_path(path: &Path) -> Option<Format> {
    find_format(path.extension()?.to_str()?)
}

/// Something a conversion cannot keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loss {
    /// Only the still image of an animation is written.
    Animation,
    /// Transparent pixels are flattened onto white.
    Transparency,
    /// Partly transparent pixels become fully transparent or fully opaque.
    PartialTransparency,
}

impl fmt::Display for Loss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Animation => "the animation is not kept; only the still image is written",
            Self::Transparency => "transparency is not kept; transparent pixels become white",
            Self::PartialTransparency => {
                "partial transparency is not kept; \
                 each pixel becomes fully transparent or fully opaque"
            }
        })
    }
}

/// What converting `source` to `fmt` loses, as `encode` writes it.
pub fn losses(source: &Source, fmt: &Format) -> Vec<Loss> {
    let mut losses = Vec::new();
    if loses_animation(source, fmt) {
        losses.push(Loss::Animation);
    }
    if !fmt.alpha && is_transparent(&source.image) {
        losses.push(Loss::Transparency);
    }
    if loses_partial_alpha(source, fmt) {
        losses.push(Loss::PartialTransparency);
    }
    losses
}

/// Whether converting `source` to `fmt` writes only the still image of an animation.
pub fn loses_animation(source: &Source, fmt: &Format) -> bool {
    source.animation.is_some() && written_animation(source, fmt).is_none()
}

/// Whether the alpha threshold makes a difference when converting `source` to `fmt`:
/// the format has no partial transparency, and a pixel to be written does.
pub fn loses_partial_alpha(source: &Source, fmt: &Format) -> bool {
    partial_alpha_image(source, fmt).is_some()
}

/// The first image written when converting `source` to `fmt` that the alpha threshold
/// changes: an animation frame, or the still image if no animation is written. `None` if
/// the threshold makes no difference.
pub fn partial_alpha_image<'a>(source: &'a Source, fmt: &Format) -> Option<Cow<'a, RgbaImage>> {
    let is_partial = |image: &RgbaImage| image.pixels().any(|p| !matches!(p[3], 0 | u8::MAX));
    if !fmt.binary_alpha() {
        return None;
    }
    if let Some(animation) = written_animation(source, fmt) {
        let mut images = animation.frames.iter().map(Frame::buffer);
        return images.find(|image| is_partial(image)).map(Cow::Borrowed);
    }
    if !has_alpha(&source.image) {
        return None;
    }
    let image = source.image.to_rgba8();
    is_partial(&image).then_some(Cow::Owned(image))
}

/// Whether any pixel is less than fully opaque.
fn is_transparent(image: &DynamicImage) -> bool {
    has_alpha(image) && image.to_rgba8().pixels().any(|p| p[3] < u8::MAX)
}

/// Why loading or converting an image failed.
#[derive(Debug)]
pub enum Error {
    /// Reading or writing a file failed.
    Io(io::Error),
    /// The image could not be decoded or encoded.
    Image(ImageError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => err.fmt(f),
            Self::Image(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Image(err) => Some(err),
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<ImageError> for Error {
    fn from(err: ImageError) -> Self {
        Self::Image(err)
    }
}

/// The frames of an animated image, composited to full-canvas RGBA.
pub struct Animation {
    pub frames: Vec<Frame>,
    /// How many times the animation plays in total; 0 means forever.
    pub plays: u32,
}

/// A decoded image, ready to convert.
pub struct Source {
    /// The format it was read from, if known.
    pub format: Option<ImageFormat>,
    /// The still image: the first frame of an animation, or an APNG's default image.
    pub image: DynamicImage,
    /// Present only for animations of two or more frames.
    pub animation: Option<Animation>,
}

/// Read an image file fully into memory, so the file is not kept open.
///
/// The format is detected from the content, or failing that (e.g. TGA, which has no
/// signature) from the file extension.
pub fn load_image(path: &Path) -> Result<Source, Error> {
    let hint = ImageFormat::from_path(path).ok();
    Ok(load_bytes(&fs::read(path)?, hint)?)
}

/// Decode an image, and its animation frames if it has any, from its encoded bytes.
///
/// The format is detected from the content; `hint` is used when it cannot be.
pub fn load_bytes(bytes: &[u8], hint: Option<ImageFormat>) -> ImageResult<Source> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(ImageError::IoError)?;
    if reader.format().is_none()
        && let Some(hint) = hint
    {
        reader.set_format(hint);
    }
    let format = reader.format();
    let image = reader.decode()?;
    let animation = read_animation(format, bytes);
    Ok(Source {
        format,
        image,
        animation,
    })
}

/// Read the frames of an animation, or `None` for a still image.
///
/// An APNG's default image is skipped when it is not part of the animation. Reading
/// stops at the first frame that cannot be decoded, e.g. in a truncated file.
fn read_animation(format: Option<ImageFormat>, bytes: &[u8]) -> Option<Animation> {
    let (frames, plays) = match format? {
        ImageFormat::Gif => {
            let decoder = GifDecoder::new(Cursor::new(bytes)).ok()?;
            (decoder.into_frames(), gif_plays(bytes))
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::new(Cursor::new(bytes)).ok()?;
            if !decoder.is_apng().ok()? {
                return None;
            }
            let decoder = decoder.apng().ok()?;
            let plays = plays_of(decoder.loop_count());
            (decoder.into_frames(), plays)
        }
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(Cursor::new(bytes)).ok()?;
            if !decoder.has_animation() {
                return None;
            }
            let plays = plays_of(decoder.loop_count());
            (decoder.into_frames(), plays)
        }
        _ => return None,
    };
    let frames: Vec<Frame> = frames.map_while(Result::ok).collect();
    (frames.len() >= 2).then_some(Animation { frames, plays })
}

/// Convert a loop count to the number of plays; 0 means forever.
fn plays_of(count: LoopCount) -> u32 {
    match count {
        LoopCount::Infinite => 0,
        LoopCount::Finite(n) => n.get(),
    }
}

/// Return how many times a GIF plays in total; 0 means forever.
///
/// The `image` crate reports a GIF without a loop count as looping forever, but such
/// a GIF plays once, so the loop count is read with the `gif` crate instead.
fn gif_plays(bytes: &[u8]) -> u32 {
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let Ok(mut decoder) = options.read_info(Cursor::new(bytes)) else {
        return 1;
    };
    // The loop count extension comes before the first frame.
    let _ = decoder.next_frame_info();
    match decoder.repeat() {
        gif::Repeat::Infinite => 0,
        // `gif` reads an explicit loop count of 0 as `Infinite`, so this is "no count".
        gif::Repeat::Finite(0) => 1,
        // GIF stores the number of extra repeats.
        gif::Repeat::Finite(n) => u32::from(n) + 1,
    }
}

/// Return the GIF repeat setting that plays `plays` times, or `None` to write no
/// loop count, which plays once.
fn gif_repeat(plays: u32) -> Option<gif::Repeat> {
    match plays {
        0 => Some(gif::Repeat::Infinite),
        1 => None,
        n => Some(gif::Repeat::Finite(
            u16::try_from(n - 1).unwrap_or(u16::MAX),
        )),
    }
}

/// Return an APNG frame delay, as a fraction of a second, close to `delay`.
fn apng_delay(delay: Delay) -> (u16, u16) {
    let (numer, denom) = delay.numer_denom_ms();
    let denom = u64::from(denom.max(1));
    let ms = (u64::from(numer) + denom / 2) / denom;
    match u16::try_from(ms) {
        Ok(ms) => (ms, 1000),
        Err(_) => (u16::try_from(ms.div_ceil(1000)).unwrap_or(u16::MAX), 1),
    }
}

fn has_alpha(image: &DynamicImage) -> bool {
    image.color().has_alpha()
}

/// Composite an image onto a solid background, returning an RGB image.
fn flatten(image: &DynamicImage, background: [u8; 3]) -> RgbImage {
    let rgba = image.to_rgba8();
    let mut flat = RgbImage::new(rgba.width(), rgba.height());
    for (out, pixel) in flat.pixels_mut().zip(rgba.pixels()) {
        let alpha = u32::from(pixel[3]);
        for channel in 0..3 {
            let fg = u32::from(pixel[channel]) * alpha;
            let bg = u32::from(background[channel]) * (255 - alpha);
            // The sum is at most 255 * 255, so the quotient fits in a u8.
            out[channel] = ((fg + bg + 127) / 255) as u8;
        }
    }
    flat
}

/// Make every pixel fully transparent if its alpha is below `threshold`, and fully
/// opaque otherwise, keeping its colour.
///
/// Fully transparent pixels stay so whatever the threshold: 0 acts as 1.
pub fn apply_alpha_threshold(image: &mut RgbaImage, threshold: u8) {
    let threshold = threshold.max(1);
    for pixel in image.pixels_mut() {
        pixel[3] = if pixel[3] < threshold { 0 } else { u8::MAX };
    }
}

const WHITE: [u8; 3] = [255, 255, 255];

/// Prepare an image for a format, before the encoder's own conversion.
///
/// Encoders that cannot store alpha drop it, which turns transparent pixels black, so
/// transparent images are flattened onto white for them first. The alpha threshold
/// is applied for formats without partial transparency. Icons are converted to RGBA
/// and scaled down to fit.
fn prepare(image: &DynamicImage, fmt: &Format, alpha_threshold: u8) -> DynamicImage {
    if !fmt.alpha && has_alpha(image) {
        return flatten(image, WHITE).into();
    }
    if fmt.binary_alpha() && has_alpha(image) {
        let mut rgba = image.to_rgba8();
        apply_alpha_threshold(&mut rgba, alpha_threshold);
        return rgba.into();
    }
    if fmt.format == ImageFormat::Ico {
        // An icon's embedded PNG must be RGBA, and at most 256 x 256: scale larger
        // images down, keeping the aspect ratio.
        let rgba: DynamicImage = image.to_rgba8().into();
        return if image.width() > ICO_MAX || image.height() > ICO_MAX {
            rgba.resize(ICO_MAX, ICO_MAX, FilterType::Lanczos3)
        } else {
            rgba
        };
    }
    image.clone()
}

const ICO_MAX: u32 = 256;

/// Convert an image to an 8-bit colour type `fmt` is sure to accept.
fn fallback_image(image: &DynamicImage, fmt: &Format) -> DynamicImage {
    if fmt.alpha && has_alpha(image) {
        image.to_rgba8().into()
    } else if has_alpha(image) {
        flatten(image, WHITE).into()
    } else {
        image.to_rgb8().into()
    }
}

/// Encode one image, letting the encoder convert its colour type where it can.
fn write_still(image: &DynamicImage, fmt: &Format) -> ImageResult<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    match fmt.format {
        // Without a subtype the PNM encoder picks one by colour type, which may not be PPM.
        ImageFormat::Pnm => image.write_with_encoder(
            PnmEncoder::new(&mut out).with_subtype(PnmSubtype::Pixmap(SampleEncoding::Binary)),
        )?,
        ImageFormat::Gif if has_alpha(image) => {
            let frame = gif_frame(&image.to_rgba8(), 1)?;
            return write_gif([Ok(frame)], None);
        }
        // Speed and quality as Pillow uses; the crate's default speed is much slower.
        ImageFormat::Avif => {
            image.write_with_encoder(AvifEncoder::new_with_speed_quality(&mut out, 6, 75))?;
        }
        format => image.write_to(&mut out, format)?,
    }
    Ok(out.into_inner())
}

/// Encode a still image, converting it to plain RGB(A) if `fmt` rejects its colour type.
fn encode_still(image: &DynamicImage, fmt: &Format, alpha_threshold: u8) -> ImageResult<Vec<u8>> {
    let image = prepare(image, fmt, alpha_threshold);
    write_still(&image, fmt).or_else(|_| write_still(&fallback_image(&image, fmt), fmt))
}

fn encode_gif(animation: &Animation, alpha_threshold: u8) -> ImageResult<Vec<u8>> {
    let frames = animation.frames.iter().map(|frame| {
        let mut buffer = frame.buffer().clone();
        apply_alpha_threshold(&mut buffer, alpha_threshold);
        // Speed 10 of 1..=30: the best quality, 1, takes very long on large animations.
        let mut gif_frame = gif_frame(&buffer, 10)?;
        gif_frame.delay = gif_delay(frame.delay());
        Ok(gif_frame)
    });
    write_gif(frames, gif_repeat(animation.plays))
}

/// Return a GIF frame delay, in hundredths of a second, close to `delay`.
fn gif_delay(delay: Delay) -> u16 {
    let (numer, denom) = delay.numer_denom_ms();
    u16::try_from(numer / denom.max(1) / 10).unwrap_or(u16::MAX)
}

/// Convert an image to a GIF frame with its own palette.
///
/// Pixels with an alpha of 0 become transparent, and all others opaque. If there are too
/// many colours they are approximated; `speed` (1..=30) trades quality for speed.
///
/// The `gif` crate can do this too, but when it approximates colours it may give
/// transparent and opaque pixels the same palette entry, making both transparent. Here
/// transparent pixels have an entry to themselves.
fn gif_frame(image: &RgbaImage, speed: i32) -> ImageResult<gif::Frame<'static>> {
    let (Ok(width), Ok(height)) = (u16::try_from(image.width()), u16::try_from(image.height()))
    else {
        return Err(ImageError::Parameter(ParameterError::from_kind(
            ParameterErrorKind::DimensionMismatch,
        )));
    };

    let has_transparent = image.pixels().any(|p| p[3] == 0);
    let max_colors = if has_transparent { 255 } else { 256 };
    let (mut palette, mut indices) = exact_palette(image, max_colors)
        .unwrap_or_else(|| reduced_palette(image, max_colors, speed));

    let mut transparent = None;
    if has_transparent {
        // At most 255 colours of 3 bytes each come before this entry.
        let index = (palette.len() / 3) as u8;
        palette.extend([0, 0, 0]);
        for (out, pixel) in indices.iter_mut().zip(image.pixels()) {
            if pixel[3] == 0 {
                *out = index;
            }
        }
        transparent = Some(index);
    }

    let mut frame = gif::Frame::from_palette_pixels(width, height, indices, palette, transparent);
    // Clear each frame before the next, so none shows through transparent pixels.
    frame.dispose = gif::DisposalMethod::Background;
    Ok(frame)
}

/// Return an RGB palette of the exact colours of the non-transparent pixels, and each
/// pixel's index in it, or `None` if there are more than `max_colors` (at most 256).
///
/// Transparent pixels get index 0.
fn exact_palette(image: &RgbaImage, max_colors: usize) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut palette = Vec::new();
    let mut indices = Vec::with_capacity(image.pixels().len());
    let mut lookup = BTreeMap::new();
    for &Rgba([r, g, b, a]) in image.pixels() {
        if a == 0 {
            indices.push(0);
            continue;
        }
        let next = lookup.len();
        let index = *lookup.entry([r, g, b]).or_insert(next);
        if index == next {
            if next == max_colors {
                return None;
            }
            palette.extend([r, g, b]);
        }
        indices.push(index as u8);
    }
    Some((palette, indices))
}

/// Return an RGB palette of `colors` colours (at most 256) that approximates the
/// non-transparent pixels, and each pixel's index in it.
///
/// Transparent pixels do not affect the palette, and get index 0.
fn reduced_palette(image: &RgbaImage, colors: usize, speed: i32) -> (Vec<u8>, Vec<u8>) {
    let opaque: Vec<u8> = image
        .pixels()
        .filter(|p| p[3] != 0)
        .flat_map(|p| [p[0], p[1], p[2], u8::MAX])
        .collect();
    let quantizer = NeuQuant::new(speed, colors, &opaque);
    let indices = image
        .pixels()
        .map(|p| match p[3] {
            0 => 0,
            _ => quantizer.index_of(&[p[0], p[1], p[2], u8::MAX]) as u8,
        })
        .collect();
    (quantizer.color_map_rgb(), indices)
}

/// Write frames as a GIF of the first frame's size; `repeat: None` writes no loop count.
fn write_gif(
    frames: impl IntoIterator<Item = ImageResult<gif::Frame<'static>>>,
    repeat: Option<gif::Repeat>,
) -> ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    let mut frames = frames.into_iter().peekable();
    let (width, height) = match frames.peek() {
        Some(Ok(frame)) => (frame.width, frame.height),
        // An error is returned by the loop below.
        _ => (0, 0),
    };
    let mut encoder = gif::Encoder::new(&mut out, width, height, &[]).map_err(gif_error)?;
    if let Some(repeat) = repeat {
        encoder.set_repeat(repeat).map_err(gif_error)?;
    }
    for frame in frames {
        encoder.write_frame(&frame?).map_err(gif_error)?;
    }
    drop(encoder);
    Ok(out)
}

fn gif_error(err: gif::EncodingError) -> ImageError {
    ImageError::Encoding(EncodingError::new(
        ImageFormatHint::Exact(ImageFormat::Gif),
        err,
    ))
}

fn png_error(err: png::EncodingError) -> ImageError {
    ImageError::Encoding(EncodingError::new(
        ImageFormatHint::Exact(ImageFormat::Png),
        err,
    ))
}

fn encode_apng(animation: &Animation) -> ImageResult<Vec<u8>> {
    let (width, height) = animation.frames[0].buffer().dimensions();
    let frame_count = u32::try_from(animation.frames.len()).unwrap_or(u32::MAX);
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .set_animated(frame_count, animation.plays)
        .map_err(png_error)?;
    let mut writer = encoder.write_header().map_err(png_error)?;
    for frame in &animation.frames {
        let (numer, denom) = apng_delay(frame.delay());
        writer.set_frame_delay(numer, denom).map_err(png_error)?;
        writer
            .write_image_data(frame.buffer().as_raw())
            .map_err(png_error)?;
    }
    writer.finish().map_err(png_error)?;
    Ok(out)
}

/// Whether every frame has the same size, as an animated encoder needs.
fn same_size(frames: &[Frame]) -> bool {
    frames
        .windows(2)
        .all(|pair| pair[0].buffer().dimensions() == pair[1].buffer().dimensions())
}

/// The animation to write when converting `source` to `fmt`, or `None` if only the still
/// image is written.
fn written_animation<'a>(source: &'a Source, fmt: &Format) -> Option<&'a Animation> {
    source
        .animation
        .as_ref()
        .filter(|animation| fmt.animated && same_size(&animation.frames))
}

/// Encode `source` in format `fmt`, returning the file's bytes.
///
/// The image keeps its own colour type if the format accepts it. Otherwise it is
/// converted to RGBA (formats with transparency) or flattened onto white (formats
/// without). Images too large for an icon are scaled down to fit 256 x 256.
///
/// If the source is an animation and `fmt` can store one (PNG and GIF), every frame
/// is written, keeping per-frame delays and the number of plays. Otherwise, or if the
/// frames differ in size, only the still image is written.
///
/// GIF has no partial transparency: pixels with an alpha below `alpha_threshold` become
/// fully transparent, and the rest fully opaque. Other formats ignore the threshold.
pub fn encode(source: &Source, fmt: &Format, alpha_threshold: u8) -> ImageResult<Vec<u8>> {
    if let Some(animation) = written_animation(source, fmt) {
        match fmt.format {
            ImageFormat::Gif => return encode_gif(animation, alpha_threshold),
            ImageFormat::Png => return encode_apng(animation),
            _ => {}
        }
    }
    encode_still(&source.image, fmt, alpha_threshold)
}

/// Write `source` to `dest` in format `fmt`; see [`encode`] for `alpha_threshold`.
///
/// Nothing is written if encoding fails.
pub fn convert(
    source: &Source,
    dest: &Path,
    fmt: &Format,
    alpha_threshold: u8,
) -> Result<(), Error> {
    let bytes = encode(source, fmt, alpha_threshold)?;
    fs::write(dest, bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{GenericImageView, ImageBuffer, Luma, LumaA, Rgb};
    use std::time::Duration;
    use tempfile::tempdir;

    const FRAME_COLORS: [[u8; 3]; 3] = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    const FRAME_DELAYS: [u64; 3] = [100, 200, 300];

    fn fmt(format: ImageFormat) -> Format {
        *FORMATS.iter().find(|f| f.format == format).unwrap()
    }

    /// `encode` with the default alpha threshold.
    fn encode(source: &Source, fmt: &Format) -> ImageResult<Vec<u8>> {
        super::encode(source, fmt, DEFAULT_ALPHA_THRESHOLD)
    }

    /// `convert` with the default alpha threshold.
    fn convert(source: &Source, dest: &Path, fmt: &Format) -> Result<(), Error> {
        super::convert(source, dest, fmt, DEFAULT_ALPHA_THRESHOLD)
    }

    /// An 8x8 image: left half opaque red, right half fully transparent.
    fn rgba_image() -> DynamicImage {
        RgbaImage::from_fn(8, 8, |x, _| {
            if x < 4 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        })
        .into()
    }

    fn still(image: DynamicImage) -> Source {
        Source {
            format: None,
            image,
            animation: None,
        }
    }

    fn make_frames(size: u32) -> Vec<Frame> {
        FRAME_COLORS
            .iter()
            .zip(FRAME_DELAYS)
            .map(|(&[r, g, b], ms)| {
                let buffer = RgbaImage::from_pixel(size, size, Rgba([r, g, b, 255]));
                Frame::from_parts(buffer, 0, 0, Delay::from_saturating_duration(ms_dur(ms)))
            })
            .collect()
    }

    fn ms_dur(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn animation(plays: u32) -> Source {
        let frames = make_frames(8);
        Source {
            format: None,
            image: frames[0].buffer().clone().into(),
            animation: Some(Animation { frames, plays }),
        }
    }

    /// Encode a three-frame GIF; `repeat: None` writes no loop count (plays once).
    fn gif_bytes(repeat: Option<Repeat>) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut out);
            if let Some(repeat) = repeat {
                encoder.set_repeat(repeat).unwrap();
            }
            encoder.encode_frames(make_frames(8)).unwrap();
        }
        out
    }

    fn delays_ms(animation: &Animation) -> Vec<u64> {
        animation
            .frames
            .iter()
            .map(|f| Duration::from(f.delay()).as_millis().try_into().unwrap())
            .collect()
    }

    fn colors(animation: &Animation) -> Vec<[u8; 3]> {
        animation
            .frames
            .iter()
            .map(|f| {
                let p = f.buffer().get_pixel(0, 0);
                [p[0], p[1], p[2]]
            })
            .collect()
    }

    /// Check that `bytes` are a `target` image, and decode them if this build can.
    ///
    /// AVIF is checked by its signature only: decoding it needs the native dav1d
    /// library, which this crate does not enable.
    fn read_back(bytes: &[u8], target: &Format) -> Option<Source> {
        if target.format == ImageFormat::Avif {
            assert_eq!(image::guess_format(bytes).ok(), Some(ImageFormat::Avif));
            return None;
        }
        let out = load_bytes(bytes, Some(target.format))
            .unwrap_or_else(|e| panic!("{}: {e}", target.label));
        assert_eq!(out.format, Some(target.format), "{}", target.label);
        Some(out)
    }

    fn rgba_at(source: &Source, x: u32, y: u32) -> [u8; 4] {
        source.image.get_pixel(x, y).0
    }

    // --- format lists ---------------------------------------------------------------

    #[test]
    fn target_formats_exclude_source() {
        let targets = target_formats(Some(ImageFormat::Png));
        assert!(targets.iter().all(|f| f.format != ImageFormat::Png));
        assert_eq!(targets.len(), FORMATS.len() - 1);
    }

    #[test]
    fn target_formats_without_source_lists_everything() {
        assert_eq!(target_formats(None), FORMATS);
    }

    #[test]
    fn target_formats_for_unlisted_source_lists_everything() {
        assert_eq!(target_formats(Some(ImageFormat::Dds)), FORMATS);
    }

    #[test]
    fn every_format_is_writable() {
        for f in FORMATS {
            assert!(f.format.writing_enabled(), "{} cannot be written", f.label);
        }
    }

    #[test]
    fn format_names() {
        assert_eq!(format_name(None), "unknown");
        assert_eq!(format_name(Some(ImageFormat::Jpeg)), "JPEG");
        assert_eq!(format_name(Some(ImageFormat::Dds)), "DDS");
    }

    // --- loading --------------------------------------------------------------------

    #[test]
    fn load_image_does_not_keep_file_open() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("still.png");
        rgba_image().save(&path).unwrap();
        let source = load_image(&path).unwrap();
        fs::remove_file(&path).unwrap(); // fails on Windows if the file is still open
        assert_eq!(source.format, Some(ImageFormat::Png));
        assert_eq!(source.image.dimensions(), (8, 8));
        assert!(source.animation.is_none());
    }

    #[test]
    fn load_image_detects_format_from_content() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("misnamed.jpg");
        rgba_image()
            .save_with_format(&path, ImageFormat::Png)
            .unwrap();
        assert_eq!(load_image(&path).unwrap().format, Some(ImageFormat::Png));
    }

    #[test]
    fn load_image_falls_back_to_extension() {
        // TGA has no signature, so only the extension identifies it.
        let dir = tempdir().unwrap();
        let path = dir.path().join("still.tga");
        rgba_image().save(&path).unwrap();
        assert_eq!(load_image(&path).unwrap().format, Some(ImageFormat::Tga));
        let unnamed = dir.path().join("still");
        fs::rename(&path, &unnamed).unwrap();
        assert!(load_image(&unnamed).is_err());
    }

    #[test]
    fn load_image_rejects_non_image() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        fs::write(&path, "not an image").unwrap();
        assert!(matches!(load_image(&path), Err(Error::Image(_))));
    }

    #[test]
    fn load_image_missing_file() {
        let err = load_image(&tempdir().unwrap().path().join("missing.png"))
            .err()
            .unwrap();
        assert!(matches!(&err, Error::Io(e) if e.kind() == io::ErrorKind::NotFound));
        assert!(std::error::Error::source(&err).is_some());
        assert!(!err.to_string().is_empty());
    }

    // --- colour helpers -------------------------------------------------------------

    #[test]
    fn has_alpha_by_color_type() {
        assert!(has_alpha(&rgba_image()));
        assert!(has_alpha(&DynamicImage::ImageLumaA8(ImageBuffer::new(
            1, 1
        ))));
        assert!(!has_alpha(&DynamicImage::ImageRgb8(ImageBuffer::new(1, 1))));
        assert!(!has_alpha(&DynamicImage::ImageLuma16(ImageBuffer::new(
            1, 1
        ))));
    }

    #[test]
    fn flatten_composites_onto_white() {
        let flat = flatten(&rgba_image(), WHITE);
        assert_eq!(flat.get_pixel(0, 0), &Rgb([255, 0, 0]));
        assert_eq!(flat.get_pixel(7, 0), &Rgb([255, 255, 255]));
    }

    #[test]
    fn flatten_custom_background_and_partial_alpha() {
        let image: DynamicImage = RgbaImage::from_pixel(1, 1, Rgba([255, 255, 255, 128])).into();
        assert_eq!(
            flatten(&image, [0, 0, 0]).get_pixel(0, 0),
            &Rgb([128, 128, 128])
        );
        assert_eq!(
            flatten(&rgba_image(), [0, 0, 0]).get_pixel(7, 0),
            &Rgb([0, 0, 0])
        );
    }

    #[test]
    fn fallback_keeps_alpha_when_format_allows() {
        let out = fallback_image(&rgba_image(), &fmt(ImageFormat::Png));
        assert_eq!(out.color(), image::ColorType::Rgba8);
    }

    #[test]
    fn fallback_flattens_alpha_for_opaque_format() {
        let out = fallback_image(&rgba_image(), &fmt(ImageFormat::Jpeg));
        assert_eq!(out.color(), image::ColorType::Rgb8);
        assert_eq!(out.get_pixel(7, 0), Rgba([255, 255, 255, 255]));
    }

    #[test]
    fn fallback_opaque_image_becomes_rgb8() {
        let image = DynamicImage::ImageLuma16(ImageBuffer::from_pixel(1, 1, Luma([1000u16])));
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            assert_eq!(
                fallback_image(&image, &fmt(format)).color(),
                image::ColorType::Rgb8
            );
        }
    }

    #[test]
    fn prepare_scales_large_icons_down() {
        let image = still(RgbaImage::new(512, 300).into());
        let out = prepare(
            &image.image,
            &fmt(ImageFormat::Ico),
            DEFAULT_ALPHA_THRESHOLD,
        );
        assert_eq!(out.dimensions(), (256, 150));
        let gray = DynamicImage::ImageLuma8(ImageBuffer::new(8, 8));
        let small = prepare(&gray, &fmt(ImageFormat::Ico), DEFAULT_ALPHA_THRESHOLD);
        assert_eq!(small.dimensions(), (8, 8));
        assert_eq!(small.color(), image::ColorType::Rgba8);
    }

    // --- animation helpers ----------------------------------------------------------

    #[test]
    fn plays_of_loop_counts() {
        assert_eq!(plays_of(LoopCount::Infinite), 0);
        assert_eq!(plays_of(LoopCount::Finite(3.try_into().unwrap())), 3);
    }

    #[test]
    fn gif_plays_reads_loop_count() {
        assert_eq!(gif_plays(&gif_bytes(None)), 1);
        assert_eq!(gif_plays(&gif_bytes(Some(Repeat::Infinite))), 0);
        assert_eq!(gif_plays(&gif_bytes(Some(Repeat::Finite(2)))), 3);
        assert_eq!(gif_plays(b"not a gif"), 1);
    }

    #[test]
    fn gif_repeat_for_plays() {
        assert!(matches!(gif_repeat(0), Some(gif::Repeat::Infinite)));
        assert!(gif_repeat(1).is_none());
        assert!(matches!(gif_repeat(3), Some(gif::Repeat::Finite(2))));
        assert!(matches!(
            gif_repeat(100_000),
            Some(gif::Repeat::Finite(u16::MAX))
        ));
    }

    #[test]
    fn apng_delay_fractions() {
        let delay = |ms| Delay::from_saturating_duration(ms_dur(ms));
        assert_eq!(apng_delay(delay(0)), (0, 1000));
        assert_eq!(apng_delay(delay(150)), (150, 1000));
        assert_eq!(apng_delay(delay(100_000)), (100, 1));
        assert_eq!(apng_delay(Delay::from_numer_denom_ms(1, 3)), (0, 1000));
        assert_eq!(
            apng_delay(Delay::from_numer_denom_ms(u32::MAX, 1)),
            (u16::MAX, 1)
        );
    }

    #[test]
    fn still_image_has_no_animation() {
        let mut out = Cursor::new(Vec::new());
        rgba_image().write_to(&mut out, ImageFormat::Png).unwrap();
        assert!(read_animation(Some(ImageFormat::Png), out.get_ref()).is_none());
        assert!(read_animation(None, out.get_ref()).is_none());
        assert!(read_animation(Some(ImageFormat::Bmp), out.get_ref()).is_none());
        assert!(read_animation(Some(ImageFormat::Gif), b"junk").is_none());
        assert!(read_animation(Some(ImageFormat::Png), b"junk").is_none());
        assert!(read_animation(Some(ImageFormat::WebP), b"junk").is_none());
    }

    #[test]
    fn still_webp_has_no_animation() {
        let bytes = encode(&still(rgba_image()), &fmt(ImageFormat::WebP)).unwrap();
        let source = load_bytes(&bytes, None).unwrap();
        assert_eq!(source.format, Some(ImageFormat::WebP));
        assert!(source.animation.is_none());
    }

    #[test]
    fn single_frame_gif_has_no_animation() {
        let bytes = encode(&still(rgba_image()), &fmt(ImageFormat::Gif)).unwrap();
        assert!(load_bytes(&bytes, None).unwrap().animation.is_none());
    }

    #[test]
    fn gif_animation_frames_are_read() {
        let source = load_bytes(&gif_bytes(Some(Repeat::Finite(2))), None).unwrap();
        let animation = source.animation.unwrap();
        assert_eq!(colors(&animation), FRAME_COLORS);
        assert_eq!(delays_ms(&animation), FRAME_DELAYS);
        assert_eq!(animation.plays, 3);
    }

    #[test]
    fn apng_default_image_is_skipped() {
        // A separate default image (grey) that is not part of the animation.
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 8, 8);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_animated(3, 0).unwrap();
        encoder.set_sep_def_img(true).unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(RgbaImage::from_pixel(8, 8, Rgba([9, 9, 9, 255])).as_raw())
            .unwrap();
        for frame in make_frames(8) {
            writer.set_frame_delay(100, 1000).unwrap();
            writer.write_image_data(frame.buffer().as_raw()).unwrap();
        }
        writer.finish().unwrap();

        let source = load_bytes(&out, None).unwrap();
        assert_eq!(rgba_at(&source, 0, 0), [9, 9, 9, 255]);
        assert_eq!(colors(&source.animation.unwrap()), FRAME_COLORS);
    }

    #[test]
    fn same_size_frames() {
        let mut frames = make_frames(8);
        assert!(same_size(&frames));
        frames[1] = make_frames(4).remove(0);
        assert!(!same_size(&frames));
    }

    // --- encode: still images -------------------------------------------------------

    #[test]
    fn convert_rgba_to_every_format() {
        for target in FORMATS {
            let bytes = encode(&still(rgba_image()), target).unwrap();
            if let Some(out) = read_back(&bytes, target) {
                assert_eq!(out.image.dimensions(), (8, 8), "{}", target.label);
            }
        }
    }

    #[test]
    fn convert_various_color_types_to_every_format() {
        let images: [DynamicImage; 7] = [
            ImageBuffer::from_pixel(4, 4, Luma([7u8])).into(),
            ImageBuffer::from_pixel(4, 4, LumaA([7u8, 128])).into(),
            ImageBuffer::from_pixel(4, 4, Rgb([1u8, 2, 3])).into(),
            ImageBuffer::from_pixel(4, 4, Luma([1000u16])).into(),
            ImageBuffer::from_pixel(4, 4, Rgb([1000u16, 2, 3])).into(),
            ImageBuffer::from_pixel(4, 4, Rgba([1000u16, 2, 3, 4])).into(),
            ImageBuffer::from_pixel(4, 4, Rgba([0.5f32, 0.2, 0.1, 1.0])).into(),
        ];
        for image in images {
            for target in FORMATS {
                let color = image.color();
                let bytes = encode(&still(image.clone()), target)
                    .unwrap_or_else(|e| panic!("{color:?} to {}: {e}", target.label));
                read_back(&bytes, target);
            }
        }
    }

    #[test]
    fn convert_to_jpeg_flattens_transparency_onto_white() {
        let bytes = encode(&still(rgba_image()), &fmt(ImageFormat::Jpeg)).unwrap();
        let [r, g, b, _] = rgba_at(&load_bytes(&bytes, None).unwrap(), 7, 0);
        assert!(r.min(g).min(b) > 240, "white, give or take JPEG artefacts");
    }

    #[test]
    fn convert_to_png_keeps_transparency() {
        let bytes = encode(&still(rgba_image()), &fmt(ImageFormat::Png)).unwrap();
        let out = load_bytes(&bytes, None).unwrap();
        assert_eq!(rgba_at(&out, 7, 0)[3], 0);
        assert_eq!(rgba_at(&out, 0, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn convert_to_ppm_writes_a_pixmap() {
        let bytes = encode(&still(rgba_image()), &fmt(ImageFormat::Pnm)).unwrap();
        assert!(bytes.starts_with(b"P6"));
    }

    #[test]
    fn convert_large_image_to_icon() {
        let bytes = encode(
            &still(RgbaImage::new(300, 300).into()),
            &fmt(ImageFormat::Ico),
        );
        assert_eq!(
            load_bytes(&bytes.unwrap(), None)
                .unwrap()
                .image
                .dimensions(),
            (256, 256)
        );
    }

    #[test]
    fn convert_writes_file() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("out.png");
        convert(&still(rgba_image()), &dest, &fmt(ImageFormat::Png)).unwrap();
        assert_eq!(load_image(&dest).unwrap().format, Some(ImageFormat::Png));
    }

    #[test]
    fn convert_reports_write_errors() {
        let dir = tempdir().unwrap();
        let dest = dir.path().join("missing-dir").join("out.png");
        let err = convert(&still(rgba_image()), &dest, &fmt(ImageFormat::Png)).unwrap_err();
        assert!(matches!(err, Error::Io(_)));
    }

    #[test]
    fn convert_reports_encode_errors_and_writes_nothing() {
        // Too large for a GIF, whose dimensions are 16-bit.
        let dir = tempdir().unwrap();
        let dest = dir.path().join("out.gif");
        let source = still(RgbaImage::new(70_000, 1).into());
        let err = convert(&source, &dest, &fmt(ImageFormat::Gif)).unwrap_err();
        assert!(matches!(&err, Error::Image(_)));
        assert!(std::error::Error::source(&err).is_some());
        assert!(!err.to_string().is_empty());
        assert!(!dest.exists());
    }

    // --- encode: animations ---------------------------------------------------------

    #[test]
    fn convert_animation_keeps_frames_timing_and_plays() {
        for format in [ImageFormat::Png, ImageFormat::Gif] {
            let bytes = encode(&animation(3), &fmt(format)).unwrap();
            let out = load_bytes(&bytes, None).unwrap();
            assert_eq!(out.format, Some(format));
            let animation = out.animation.unwrap();
            assert_eq!(colors(&animation), FRAME_COLORS, "{format:?}");
            assert_eq!(delays_ms(&animation), FRAME_DELAYS, "{format:?}");
            assert_eq!(animation.plays, 3, "{format:?}");
        }
    }

    #[test]
    fn convert_animation_keeps_once_and_forever() {
        for format in [ImageFormat::Png, ImageFormat::Gif] {
            for plays in [0, 1] {
                let bytes = encode(&animation(plays), &fmt(format)).unwrap();
                let out = load_bytes(&bytes, None).unwrap().animation.unwrap();
                assert_eq!(out.plays, plays, "{format:?}");
            }
        }
    }

    #[test]
    fn convert_animation_to_still_format() {
        for format in [ImageFormat::Jpeg, ImageFormat::WebP] {
            let bytes = encode(&animation(0), &fmt(format)).unwrap();
            let out = load_bytes(&bytes, None).unwrap();
            assert!(out.animation.is_none());
            let [r, g, b, _] = rgba_at(&out, 0, 0);
            assert!(
                r > 240 && g < 15 && b < 15,
                "{format:?}: the first frame, red"
            );
        }
    }

    #[test]
    fn convert_animation_with_mixed_frame_sizes_writes_still() {
        let mut source = animation(0);
        source.animation.as_mut().unwrap().frames[1] = make_frames(4).remove(0);
        let bytes = encode(&source, &fmt(ImageFormat::Png)).unwrap();
        assert!(load_bytes(&bytes, None).unwrap().animation.is_none());
    }

    #[test]
    fn convert_apng_reports_encode_errors() {
        let mut source = animation(0);
        // A frame whose buffer is too short for its dimensions cannot be built, so use
        // an empty one: PNG rejects zero-sized images.
        let anim = source.animation.as_mut().unwrap();
        for frame in &mut anim.frames {
            *frame = Frame::new(RgbaImage::new(0, 0));
        }
        assert!(encode(&source, &fmt(ImageFormat::Png)).is_err());
    }

    // --- transparency in GIFs -------------------------------------------------------

    const ALPHAS: [u8; 8] = [0, 1, 64, 127, 128, 218, 254, 255];

    /// A row of red pixels with the alphas in `ALPHAS`.
    fn alpha_row() -> RgbaImage {
        RgbaImage::from_fn(8, 1, |x, _| Rgba([255, 0, 0, ALPHAS[x as usize]]))
    }

    fn animated(frames: Vec<RgbaImage>) -> Source {
        Source {
            format: None,
            image: frames[0].clone().into(),
            animation: Some(Animation {
                frames: frames.into_iter().map(Frame::new).collect(),
                plays: 0,
            }),
        }
    }

    fn alphas(image: &RgbaImage) -> Vec<u8> {
        image.pixels().map(|p| p[3]).collect()
    }

    #[test]
    fn gif_applies_the_alpha_threshold_to_stills_and_animations() {
        let gif = fmt(ImageFormat::Gif);
        for (threshold, transparent) in [(0, 1), (1, 1), (64, 2), (128, 4), (255, 7)] {
            let expected: Vec<u8> = (0..8)
                .map(|i| if i < transparent { 0 } else { 255 })
                .collect();

            let bytes = super::encode(&still(alpha_row().into()), &gif, threshold).unwrap();
            let out = load_bytes(&bytes, None).unwrap().image.to_rgba8();
            assert_eq!(alphas(&out), expected, "still, {threshold}");
            assert_eq!(out.get_pixel(7, 0), &Rgba([255, 0, 0, 255]));

            let source = animated(vec![alpha_row(), alpha_row()]);
            let bytes = super::encode(&source, &gif, threshold).unwrap();
            for frame in load_bytes(&bytes, None).unwrap().animation.unwrap().frames {
                assert_eq!(alphas(frame.buffer()), expected, "animated, {threshold}");
            }
        }
    }

    #[test]
    fn gif_threshold_holds_with_a_reduced_palette() {
        // Far more than 256 colours, so the encoder has to approximate them.
        let image = RgbaImage::from_fn(64, 64, |x, y| {
            Rgba([(x * 4) as u8, (y * 4) as u8, 90, (x * 4) as u8])
        });
        let mut expected = image.clone();
        apply_alpha_threshold(&mut expected, DEFAULT_ALPHA_THRESHOLD);
        let bytes = encode(&still(image.into()), &fmt(ImageFormat::Gif)).unwrap();
        let out = load_bytes(&bytes, None).unwrap().image.to_rgba8();
        assert_eq!(alphas(&out), alphas(&expected));
    }

    /// Left half opaque white, right half many-coloured, with one soft white pixel: too
    /// few for the quantizer to keep it apart from the opaque white.
    fn mostly_opaque() -> RgbaImage {
        let mut image = RgbaImage::from_fn(256, 256, |x, y| {
            if x < 128 {
                Rgba([255, 255, 255, 255])
            } else {
                let (x, y) = ((x * 255 / 256) as u8, (y * 255 / 256) as u8);
                Rgba([x, y, x ^ y, 255])
            }
        });
        image.put_pixel(32, 128, Rgba([255, 255, 255, 100]));
        image
    }

    #[test]
    fn gif_keeps_opaque_pixels_that_resemble_transparent_ones() {
        let gif = fmt(ImageFormat::Gif);
        let image = mostly_opaque();
        let mut expected = image.clone();
        apply_alpha_threshold(&mut expected, DEFAULT_ALPHA_THRESHOLD);

        let bytes = encode(&still(image.clone().into()), &gif).unwrap();
        let out = load_bytes(&bytes, None).unwrap().image.to_rgba8();
        assert!(alphas(&out) == alphas(&expected), "still");

        let bytes = encode(&animated(vec![image.clone(), image]), &gif).unwrap();
        let out = load_bytes(&bytes, None).unwrap().animation.unwrap();
        assert_eq!(out.frames.len(), 2);
        for (i, frame) in out.frames.iter().enumerate() {
            assert!(alphas(frame.buffer()) == alphas(&expected), "frame {i}");
        }
    }

    #[test]
    fn gif_frame_reserves_a_palette_entry_for_transparency() {
        // `colors` opaque greens and blues, then possibly a transparent pixel.
        let image = |colors: u32, transparent: bool| {
            RgbaImage::from_fn(colors + u32::from(transparent), 1, |x, _| {
                let alpha = if x < colors { 255 } else { 0 };
                Rgba([0, (x % 256) as u8, (x / 256) as u8, alpha])
            })
        };
        // Colours, any transparency, palette size, whether colours are kept exactly.
        let cases = [
            (0, true, 1, true),
            (255, true, 256, true),
            (256, true, 256, false),
            (256, false, 256, true),
            (257, false, 256, false),
        ];
        for (colors, has_transparent, size, exact) in cases {
            let image = image(colors, has_transparent);
            let frame = gif_frame(&image, 1).unwrap();
            let palette = frame.palette.as_ref().unwrap();
            assert_eq!(palette.len(), size * 3, "{colors} {has_transparent}");
            assert_eq!(frame.transparent.is_some(), has_transparent);
            let mut same = true;
            for (pixel, &index) in image.pixels().zip(frame.buffer.iter()) {
                assert_eq!(pixel[3] == 0, frame.transparent == Some(index));
                let entry = &palette[usize::from(index) * 3..][..3];
                same &= pixel[3] == 0 || entry == &pixel.0[..3];
            }
            assert_eq!(same, exact, "{colors} {has_transparent}");
        }
    }

    #[test]
    fn gif_delay_in_hundredths() {
        let delay = |ms| gif_delay(Delay::from_numer_denom_ms(ms, 1));
        assert_eq!(delay(0), 0);
        assert_eq!(delay(100), 10);
        assert_eq!(delay(u32::MAX), u16::MAX);
        assert_eq!(gif_delay(Delay::from_numer_denom_ms(100, 3)), 3);
    }

    #[test]
    fn other_formats_ignore_the_alpha_threshold() {
        let png = fmt(ImageFormat::Png);
        let bytes = super::encode(&still(alpha_row().into()), &png, 200).unwrap();
        let out = load_bytes(&bytes, None).unwrap().image.to_rgba8();
        assert_eq!(alphas(&out), ALPHAS);
    }

    #[test]
    fn gif_animation_leaves_no_trails() {
        // An opaque square moving right over a transparent background.
        let frames: Vec<RgbaImage> = (0..3)
            .map(|i| {
                RgbaImage::from_fn(12, 4, |x, _| {
                    let alpha = if x / 4 == i { 255 } else { 0 };
                    Rgba([255, 0, 0, alpha])
                })
            })
            .collect();
        let bytes = encode(&animated(frames.clone()), &fmt(ImageFormat::Gif)).unwrap();
        let out = load_bytes(&bytes, None).unwrap().animation.unwrap();
        assert_eq!(out.frames.len(), frames.len());
        for (i, (frame, expected)) in out.frames.iter().zip(&frames).enumerate() {
            assert_eq!(alphas(frame.buffer()), alphas(expected), "frame {i}");
        }
    }

    #[test]
    fn losses_of_partial_transparency() {
        let gif = fmt(ImageFormat::Gif);
        let partial = still(alpha_row().into());
        assert_eq!(losses(&partial, &gif), vec![Loss::PartialTransparency]);
        assert!(losses(&partial, &fmt(ImageFormat::Png)).is_empty());
        assert!(losses(&still(rgba_image()), &gif).is_empty());
        assert!(Loss::PartialTransparency.to_string().contains("partial"));

        // Every frame counts, not just the first.
        let opaque = RgbaImage::from_pixel(8, 1, Rgba([0, 0, 0, 255]));
        let source = animated(vec![opaque, alpha_row()]);
        assert_eq!(losses(&source, &gif), vec![Loss::PartialTransparency]);
    }

    // --- format lookup and losses ---------------------------------------------------

    #[test]
    fn find_format_by_extension_or_name() {
        let cases = [
            ("png", ImageFormat::Png),
            ("PNG", ImageFormat::Png),
            ("jpg", ImageFormat::Jpeg),
            ("jpeg", ImageFormat::Jpeg),
            ("JPEG", ImageFormat::Jpeg),
            ("tif", ImageFormat::Tiff),
            ("tiff", ImageFormat::Tiff),
            ("ppm", ImageFormat::Pnm),
            ("pnm", ImageFormat::Pnm),
            ("ico", ImageFormat::Ico),
            ("windows icon", ImageFormat::Ico),
            ("WebP", ImageFormat::WebP),
        ];
        for (name, format) in cases {
            assert_eq!(find_format(name).map(|f| f.format), Some(format), "{name}");
        }
    }

    #[test]
    fn find_format_rejects_unknown_and_unwritable() {
        for name in ["", "xyz", ".png", "hdr", "exr"] {
            assert_eq!(find_format(name), None, "{name}");
        }
    }

    #[test]
    fn every_format_is_found_by_its_extension_and_label() {
        for f in FORMATS {
            assert_eq!(find_format(f.extension), Some(*f));
            assert_eq!(find_format(f.label), Some(*f));
        }
    }

    #[test]
    fn format_for_path_uses_the_extension() {
        let found = |p: &str| format_for_path(Path::new(p)).map(|f| f.format);
        assert_eq!(found("out/a.JPG"), Some(ImageFormat::Jpeg));
        assert_eq!(found("a.tar.webp"), Some(ImageFormat::WebP));
        assert_eq!(found("a"), None);
        assert_eq!(found("a.xyz"), None);
        assert_eq!(found("out/"), None);
    }

    #[test]
    fn losses_of_an_animation() {
        let source = animation(0);
        assert!(losses(&source, &fmt(ImageFormat::Gif)).is_empty());
        assert!(losses(&source, &fmt(ImageFormat::Png)).is_empty());
        assert_eq!(
            losses(&source, &fmt(ImageFormat::WebP)),
            vec![Loss::Animation]
        );
    }

    #[test]
    fn losses_of_an_animation_with_frames_of_different_sizes() {
        let mut source = animation(0);
        source.animation.as_mut().unwrap().frames[1] = make_frames(4).remove(0);
        assert_eq!(
            losses(&source, &fmt(ImageFormat::Gif)),
            vec![Loss::Animation]
        );
    }

    #[test]
    fn losses_of_transparency() {
        let source = still(rgba_image());
        assert!(losses(&source, &fmt(ImageFormat::Png)).is_empty());
        assert_eq!(
            losses(&source, &fmt(ImageFormat::Jpeg)),
            vec![Loss::Transparency]
        );
        // An alpha channel that is fully opaque loses nothing.
        let opaque = still(RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 255])).into());
        assert!(losses(&opaque, &fmt(ImageFormat::Jpeg)).is_empty());
        let rgb = still(ImageBuffer::from_pixel(2, 2, Rgb([1u8, 2, 3])).into());
        assert!(losses(&rgb, &fmt(ImageFormat::Bmp)).is_empty());
    }

    #[test]
    fn losses_can_be_both() {
        let mut source = animation(0);
        source.image = rgba_image();
        assert_eq!(
            losses(&source, &fmt(ImageFormat::Jpeg)),
            vec![Loss::Animation, Loss::Transparency]
        );
        assert!(Loss::Animation.to_string().contains("animation"));
        assert!(Loss::Transparency.to_string().contains("transparen"));
    }
}

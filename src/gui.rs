//! eframe (egui) graphical interface.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use eframe::egui::{
    self, Align2, Button, ColorImage, ComboBox, FontId, Rect, Sense, Slider, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use image::{DynamicImage, GenericImageView, ImageFormat, ImageResult, RgbaImage};
use rfd::{FileDialog, MessageDialog, MessageLevel};

use crate::convert::{
    DEFAULT_ALPHA_THRESHOLD, Format, Loss, Source, apply_alpha_threshold, encode, format_name,
    load_image, loses_animation, partial_alpha_image, target_formats,
};

const PROMPT: &str = "Drop an image file here\nor click Open…";

/// The window icon; `build.rs` embeds the same one in the Windows executables.
const ICON: &[u8] = include_bytes!("../assets/icon.ico");

const REPOSITORY: &str = "https://github.com/vangroan/imgconv";

/// The third-party notices, which releases ship next to the executable.
const NOTICES_FILE: &str = "license.html";

/// Preview textures larger than this on either side are scaled down when loaded.
const MAX_TEXTURE_SIDE: u32 = 2048;

/// Padding between the preview area's border and the image.
const PREVIEW_PAD: f32 = 8.0;

/// Format a file size for display, e.g. `1.5 KB`.
pub fn format_size(num_bytes: u64) -> String {
    // Display only: the precision lost converting to f64 does not matter.
    #[allow(clippy::cast_precision_loss)]
    let mut size = num_bytes as f64;
    for unit in ["B", "KB", "MB"] {
        if size < 1024.0 {
            return if unit == "B" {
                format!("{size:.0} {unit}")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.0;
    }
    format!("{size:.1} GB")
}

/// The size to draw an image of `image` pixels in `area`: as large as fits, keeping its
/// aspect ratio, but never larger than its own size.
pub fn fit_size(image: (u32, u32), area: Vec2) -> Vec2 {
    let size = Vec2::new(image.0 as f32, image.1 as f32);
    if size.x <= 0.0 || size.y <= 0.0 {
        return Vec2::ZERO;
    }
    let scale = (area.x / size.x).min(area.y / size.y).clamp(0.0, 1.0);
    size * scale
}

/// The path of the third-party notices in `dir`, or `None` if they are not there.
fn find_notices(dir: &Path) -> Option<PathBuf> {
    let path = dir.join(NOTICES_FILE);
    path.is_file().then_some(path)
}

/// Decode the window icon.
fn window_icon() -> ImageResult<egui::IconData> {
    let icon = image::load_from_memory_with_format(ICON, ImageFormat::Ico)?.into_rgba8();
    let (width, height) = icon.dimensions();
    Ok(egui::IconData {
        rgba: icon.into_raw(),
        width,
        height,
    })
}

/// The image the window shows and converts.
struct Loaded {
    path: PathBuf,
    source: Arc<Source>,
    /// The image as loaded, scaled down to fit a texture.
    preview: RgbaImage,
    /// The image to show when the alpha threshold is used, scaled down like `preview`: the
    /// first one written that has partial transparency, so the slider's effect is visible.
    /// `None` if no target format loses partial transparency the image has.
    threshold_preview: Option<RgbaImage>,
    /// What the window shows: `preview`, or `threshold_preview` with the threshold applied.
    texture: TextureHandle,
    targets: Vec<Format>,
    selected: usize,
    alpha_threshold: u8,
}

impl Loaded {
    fn format(&self) -> Option<Format> {
        self.targets.get(self.selected).copied()
    }

    /// Whether the alpha threshold affects converting to the selected format.
    fn uses_alpha_threshold(&self) -> bool {
        self.threshold_preview.is_some() && self.format().is_some_and(|f| f.binary_alpha())
    }

    /// The notice to show if converting to the selected format drops the animation.
    fn animation_notice(&self) -> Option<String> {
        let format = self.format()?;
        loses_animation(&self.source, &format)
            .then(|| format!("⚠ {}: {}.", format.label, Loss::Animation))
    }

    /// The preview for the selected format and alpha threshold.
    fn current_preview(&self) -> ColorImage {
        match &self.threshold_preview {
            Some(image) if self.uses_alpha_threshold() => {
                preview_image(image, Some(self.alpha_threshold))
            }
            _ => preview_image(&self.preview, None),
        }
    }

    /// Redraw the preview after the format or the alpha threshold changed.
    fn update_texture(&mut self) {
        if self.threshold_preview.is_none() {
            return; // the preview is always the image as loaded
        }
        self.texture
            .set(self.current_preview(), TextureOptions::LINEAR);
    }
}

/// Convert an image to RGBA, scaled down if it is too large for a texture.
fn scale_to_texture(image: &DynamicImage) -> RgbaImage {
    if image.width() > MAX_TEXTURE_SIDE || image.height() > MAX_TEXTURE_SIDE {
        image
            .thumbnail(MAX_TEXTURE_SIDE, MAX_TEXTURE_SIDE)
            .to_rgba8()
    } else {
        image.to_rgba8()
    }
}

/// The preview to show, with the alpha threshold applied if there is one.
///
/// The threshold is applied after scaling down, to keep the slider responsive, so the
/// edges of images larger than `MAX_TEXTURE_SIDE` are approximate.
fn preview_image(preview: &RgbaImage, alpha_threshold: Option<u8>) -> ColorImage {
    let size = [preview.width() as usize, preview.height() as usize];
    match alpha_threshold {
        None => ColorImage::from_rgba_unmultiplied(size, preview.as_raw()),
        Some(threshold) => {
            let mut image = preview.clone();
            apply_alpha_threshold(&mut image, threshold);
            ColorImage::from_rgba_unmultiplied(size, image.as_raw())
        }
    }
}

/// A conversion running on a worker thread.
struct Job {
    format: Format,
    result: Receiver<ImageResult<Vec<u8>>>,
}

/// A finished conversion, held in memory until it is saved.
struct Converted {
    format: Format,
    bytes: Vec<u8>,
}

/// The open About dialog.
struct About {
    /// Where the third-party notices are, if they were found.
    notices: Option<PathBuf>,
}

impl About {
    fn new() -> Self {
        let exe = std::env::current_exe().ok();
        Self {
            notices: exe.as_deref().and_then(Path::parent).and_then(find_notices),
        }
    }

    /// Draw the dialog. Returns whether it was closed.
    fn show(&self, ctx: &egui::Context) -> bool {
        let modal = egui::Modal::new(egui::Id::unique("about")).show(ctx, |ui| {
            ui.set_width(280.0);
            ui.heading("imgconv");
            ui.label(concat!("Version ", env!("CARGO_PKG_VERSION")));
            ui.add_space(8.0);
            ui.label("Converts image files between formats.");
            ui.label("Licensed under MIT or Apache-2.0.");
            ui.add_space(8.0);
            ui.hyperlink_to("Source code", REPOSITORY);
            let link = ui
                .add_enabled(
                    self.notices.is_some(),
                    egui::Link::new("Third-party notices"),
                )
                .on_disabled_hover_text(format!(
                    "{NOTICES_FILE} is not in the same folder as the program."
                ));
            if link.clicked()
                && let Some(path) = &self.notices
                // Not egui's `open_url`: it uses the browser's handler for http links,
                // which may not open local files, and it only logs errors.
                && let Err(err) = open::that_detached(path)
            {
                show_error("Cannot open the notices", &err.to_string());
            }
            ui.add_space(8.0);
            ui.button("Close").clicked()
        });
        modal.inner || modal.should_close()
    }
}

#[derive(Default)]
struct App {
    loaded: Option<Loaded>,
    job: Option<Job>,
    converted: Option<Converted>,
    status: String,
    about: Option<About>,
}

/// What the user asked for this frame, acted on once the UI is drawn.
enum Action {
    Open,
    FormatChanged,
    ThresholdChanged,
    Convert,
    Save,
    About,
}

fn show_error(title: &str, message: &str) {
    MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title(title)
        .set_description(message)
        .show();
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl App {
    fn load(&mut self, ctx: &egui::Context, path: PathBuf) {
        let source = match load_image(&path) {
            Ok(source) => source,
            Err(err) => {
                show_error(
                    "Cannot open image",
                    &format!("{}\n\n{err}", file_name(&path)),
                );
                return;
            }
        };

        let preview = scale_to_texture(&source.image);
        let texture = ctx.load_texture(
            "preview",
            preview_image(&preview, None),
            TextureOptions::LINEAR,
        );
        let targets = target_formats(source.format);
        let threshold_preview = targets
            .iter()
            .find_map(|f| partial_alpha_image(&source, f))
            .map(|image| scale_to_texture(&image.into_owned().into()));

        self.discard_converted();
        self.status.clear();
        let mut loaded = Loaded {
            path,
            source: Arc::new(source),
            preview,
            threshold_preview,
            texture,
            targets,
            selected: 0,
            alpha_threshold: DEFAULT_ALPHA_THRESHOLD,
        };
        loaded.update_texture();
        self.loaded = Some(loaded);
    }

    fn discard_converted(&mut self) {
        self.job = None; // a running worker's result is dropped when it arrives
        self.converted = None;
    }

    fn browse(&mut self, ctx: &egui::Context) {
        if let Some(path) = FileDialog::new().set_title("Open image").pick_file() {
            self.load(ctx, path);
        }
    }

    fn start_conversion(&mut self, ctx: &egui::Context) {
        let Some(loaded) = &self.loaded else { return };
        let Some(format) = loaded.format() else {
            return;
        };
        let source = Arc::clone(&loaded.source);
        let alpha_threshold = loaded.alpha_threshold;
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            // The receiver is gone if the conversion was discarded; nothing to do then.
            let _ = sender.send(encode(&source, &format, alpha_threshold));
            ctx.request_repaint();
        });
        self.discard_converted();
        self.job = Some(Job {
            format,
            result: receiver,
        });
        self.status = format!("Converting to {}…", format.label);
    }

    fn poll_conversion(&mut self) {
        let Some(job) = &self.job else { return };
        let result = match job.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(image::ImageError::IoError(
                std::io::Error::other("the conversion stopped"),
            )),
        };
        let format = job.format;
        self.job = None;
        match result {
            Ok(bytes) => {
                self.status = format!(
                    "Converted to {} ({}). Click Save… to keep a copy.",
                    format.label,
                    format_size(bytes.len() as u64)
                );
                self.converted = Some(Converted { format, bytes });
            }
            Err(err) => {
                self.status.clear();
                show_error(
                    "Conversion failed",
                    &format!("Could not convert to {}.\n\n{err}", format.label),
                );
            }
        }
    }

    fn save(&mut self) {
        let (Some(loaded), Some(converted)) = (&self.loaded, &self.converted) else {
            return;
        };
        let fmt = converted.format;
        let stem = loaded
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let mut dialog = FileDialog::new()
            .set_title("Save converted image")
            .set_file_name(format!("{stem}.{}", fmt.extension))
            .add_filter(fmt.label, &[fmt.extension])
            .add_filter("All files", &["*"]);
        if let Some(dir) = loaded.path.parent() {
            dialog = dialog.set_directory(dir);
        }
        let Some(dest) = dialog.save_file() else {
            return;
        };
        if let Err(err) = std::fs::write(&dest, &converted.bytes) {
            show_error("Save failed", &err.to_string());
            return;
        }
        self.status = format!("Saved {}", dest.display());
    }

    fn info_text(&self) -> String {
        let Some(loaded) = &self.loaded else {
            return "No image loaded".to_owned();
        };
        let image = &loaded.source.image;
        let (width, height) = image.dimensions();
        let frames = loaded
            .source
            .animation
            .as_ref()
            .map_or_else(String::new, |a| format!(", {} frames", a.frames.len()));
        format!(
            "{}  —  {}, {width} x {height}, {:?}{frames}",
            file_name(&loaded.path),
            format_name(loaded.source.format),
            image.color(),
        )
    }

    fn controls(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.label(self.info_text());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Open…").clicked() {
                action = Some(Action::Open);
            }
            ui.add_space(8.0);
            ui.label("Convert to:");
            let has_targets = self.loaded.as_ref().is_some_and(|l| !l.targets.is_empty());
            ui.add_enabled_ui(has_targets, |ui| {
                let selected_text = self
                    .loaded
                    .as_ref()
                    .and_then(Loaded::format)
                    .map_or("", |f| f.label);
                ComboBox::from_id_salt("format")
                    .selected_text(selected_text)
                    .width(140.0)
                    .show_ui(ui, |ui| {
                        if let Some(loaded) = &mut self.loaded {
                            for (index, format) in loaded.targets.iter().enumerate() {
                                let response =
                                    ui.selectable_value(&mut loaded.selected, index, format.label);
                                if response.changed() {
                                    action = Some(Action::FormatChanged);
                                }
                            }
                        }
                    });
            });
            let converting = self.job.is_some();
            if ui
                .add_enabled(has_targets && !converting, Button::new("Convert"))
                .clicked()
            {
                action = Some(Action::Convert);
            }
            if ui
                .add_enabled(self.converted.is_some(), Button::new("Save…"))
                .clicked()
            {
                action = Some(Action::Save);
            }
            if ui.button("About").clicked() {
                action = Some(Action::About);
            }
            if converting {
                ui.spinner();
            }
        });
        if let Some(loaded) = &mut self.loaded
            && loaded.uses_alpha_threshold()
        {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = ui.label("Transparency threshold:");
                let slider = ui
                    .add(Slider::new(&mut loaded.alpha_threshold, 1..=u8::MAX))
                    .labelled_by(label.id)
                    .on_hover_text(format!(
                        "{} has no partial transparency. Pixels with an alpha below this \
                         become transparent, and the rest opaque.",
                        loaded.format().map_or("", |f| f.label)
                    ));
                if slider.changed() {
                    action = Some(Action::ThresholdChanged);
                }
            });
        }
        if let Some(notice) = self.loaded.as_ref().and_then(Loaded::animation_notice) {
            ui.add_space(4.0);
            ui.colored_label(ui.visuals().warn_fg_color, notice);
        }
        ui.add_space(4.0);
        ui.weak(&self.status);
        action
    }

    fn preview(&self, ui: &mut egui::Ui) {
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        let visuals = ui.visuals();
        let stroke = if hovering {
            visuals.selection.stroke
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        ui.painter()
            .rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);

        match &self.loaded {
            Some(loaded) => {
                let size = fit_size(
                    loaded.source.image.dimensions(),
                    rect.shrink(PREVIEW_PAD).size(),
                );
                let image_rect = Rect::from_center_size(rect.center(), size);
                egui::Image::new(&loaded.texture).paint_at(ui, image_rect);
            }
            None => {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    PROMPT,
                    FontId::proportional(15.0),
                    visuals.text_color(),
                );
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_conversion();

        let mut action = None;
        egui::Panel::bottom("controls").show(ui, |ui| {
            ui.add_space(8.0);
            action = self.controls(ui);
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ui, |ui| self.preview(ui));

        if self.about.as_ref().is_some_and(|about| about.show(&ctx)) {
            self.about = None;
        }

        // Accept files dropped anywhere on the window.
        if let Some(path) =
            ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()))
        {
            self.load(&ctx, path);
        }
        match action {
            Some(Action::Open) => self.browse(&ctx),
            Some(Action::FormatChanged | Action::ThresholdChanged) => {
                self.discard_converted();
                self.status.clear();
                if let Some(loaded) = &mut self.loaded {
                    loaded.update_texture();
                }
            }
            Some(Action::Convert) => self.start_conversion(&ctx),
            Some(Action::Save) => self.save(),
            Some(Action::About) => self.about = Some(About::new()),
            None => {}
        }
    }
}

/// Open the window and run until it is closed.
pub fn main() -> ExitCode {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("imgconv")
        .with_inner_size([640.0, 520.0])
        .with_min_inner_size([530.0, 360.0])
        .with_drag_and_drop(true);
    if let Ok(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    match eframe::run_native(
        "imgconv",
        options,
        Box::new(|_cc| Ok(Box::<App>::default())),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("imgconv: {err}");
            show_error("imgconv", &err.to_string());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{Animation, find_format};
    use image::{Frame, Rgba};

    /// Load an animated PNG with a one-pixel frame of each colour, without opening a
    /// window.
    fn load_animation(pixels: &[[u8; 4]]) -> App {
        let frames: Vec<Frame> = pixels
            .iter()
            .map(|&pixel| Frame::new(RgbaImage::from_pixel(1, 1, Rgba(pixel))))
            .collect();
        let source = Source {
            format: None,
            image: frames[0].buffer().clone().into(),
            animation: Some(Animation { frames, plays: 0 }),
        };
        let png = find_format("png").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        std::fs::write(&path, encode(&source, &png, 128).unwrap()).unwrap();
        let mut app = App::default();
        app.load(&egui::Context::default(), path);
        app
    }

    /// Load a one-pixel PNG with the given alpha, without opening a window.
    fn load_pixel(alpha: u8) -> App {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, alpha]))
            .save(&path)
            .unwrap();
        let mut app = App::default();
        app.load(&egui::Context::default(), path);
        app
    }

    #[test]
    fn info_shows_the_frame_count_only_for_animations() {
        let animated = load_animation(&[[255, 0, 0, 255], [0, 255, 0, 255]]);
        assert_eq!(
            animated.info_text(),
            "a.png  —  PNG, 1 x 1, Rgba8, 2 frames"
        );
        assert_eq!(load_pixel(255).info_text(), "a.png  —  PNG, 1 x 1, Rgba8");
    }

    #[test]
    fn notice_is_shown_only_when_an_animation_is_lost() {
        let animated = load_animation(&[[255, 0, 0, 255], [0, 255, 0, 255]]);
        for (app, is_animated) in [(animated, true), (load_pixel(255), false)] {
            let mut loaded = app.loaded.unwrap();
            for index in 0..loaded.targets.len() {
                loaded.selected = index;
                let format = loaded.format().unwrap();
                assert_eq!(
                    loaded.animation_notice().is_some(),
                    is_animated && !format.animated,
                    "{}",
                    format.label
                );
            }
        }
    }

    #[test]
    fn threshold_is_used_only_for_gif_with_partial_alpha() {
        for (alpha, partial) in [(0, false), (100, true), (255, false)] {
            let mut loaded = load_pixel(alpha).loaded.unwrap();
            assert_eq!(loaded.alpha_threshold, DEFAULT_ALPHA_THRESHOLD);
            for index in 0..loaded.targets.len() {
                loaded.selected = index;
                let is_gif = loaded.format().unwrap().format == ImageFormat::Gif;
                assert_eq!(loaded.uses_alpha_threshold(), partial && is_gif, "{alpha}");
            }
        }
    }

    #[test]
    fn preview_applies_the_threshold() {
        let preview = RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, 100]));
        let alpha = |threshold| preview_image(&preview, threshold).pixels()[0].a();
        assert_eq!(alpha(None), 100);
        assert_eq!(alpha(Some(100)), 255);
        assert_eq!(alpha(Some(101)), 0);
    }

    #[test]
    fn threshold_preview_shows_the_first_frame_with_partial_alpha() {
        let app = load_animation(&[[255, 0, 0, 255], [0, 255, 0, 100], [0, 0, 255, 50]]);
        let mut loaded = app.loaded.unwrap();

        for index in 0..loaded.targets.len() {
            loaded.selected = index;
            let is_gif = loaded.format().unwrap().format == ImageFormat::Gif;
            for (threshold, gif_pixel) in [(100, [0, 255, 0, 255]), (101, [0, 0, 0, 0])] {
                loaded.alpha_threshold = threshold;
                let expected = if is_gif { gif_pixel } else { [255, 0, 0, 255] };
                assert_eq!(loaded.current_preview().pixels()[0].to_array(), expected);
            }
        }
    }

    #[test]
    fn notices_are_found_only_if_they_exist() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(find_notices(dir.path()), None);

        let path = dir.path().join(NOTICES_FILE);
        std::fs::write(&path, "").unwrap();
        assert_eq!(find_notices(dir.path()), Some(path));
    }

    #[test]
    fn window_icon_decodes() {
        let icon = window_icon().unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }

    #[test]
    fn format_sizes() {
        let cases = [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KB"),
            (1536, "1.5 KB"),
            (1024u64.pow(2), "1.0 MB"),
            (5 * 1024u64.pow(3), "5.0 GB"),
            (2048 * 1024u64.pow(3), "2048.0 GB"),
        ];
        for (num_bytes, expected) in cases {
            assert_eq!(format_size(num_bytes), expected);
        }
    }

    #[test]
    fn fit_never_upscales() {
        assert_eq!(
            fit_size((100, 50), Vec2::new(400.0, 400.0)),
            Vec2::new(100.0, 50.0)
        );
    }

    #[test]
    fn fit_scales_down_keeping_aspect() {
        assert_eq!(
            fit_size((400, 200), Vec2::new(100.0, 100.0)),
            Vec2::new(100.0, 50.0)
        );
        assert_eq!(
            fit_size((200, 400), Vec2::new(100.0, 100.0)),
            Vec2::new(50.0, 100.0)
        );
    }

    #[test]
    fn fit_degenerate_sizes() {
        assert_eq!(fit_size((0, 10), Vec2::new(100.0, 100.0)), Vec2::ZERO);
        assert_eq!(fit_size((10, 10), Vec2::new(-5.0, 100.0)), Vec2::ZERO);
    }
}

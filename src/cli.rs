//! Command-line entry point.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};

use crate::convert::{
    DEFAULT_ALPHA_THRESHOLD, FORMATS, Format, encode, find_format, format_for_path, load_image,
    losses,
};

const EXAMPLES: &str = "\
Examples:
  imgconv photo.png --to webp             Write photo.webp next to photo.png
  imgconv photo.png -o out/thumb.jpg      Take the format from the extension
  imgconv *.bmp --to png -o converted/    Convert several files into a folder";

/// Convert image files between formats.
#[derive(Debug, PartialEq, Eq, Parser)]
#[command(name = "imgconv", version, arg_required_else_help = true, after_help = EXAMPLES)]
pub struct Cli {
    /// Image files to convert
    #[arg(value_name = "INPUT", required_unless_present_any = ["gui", "list_formats"])]
    pub inputs: Vec<PathBuf>,

    /// Target format, by extension or name, e.g. png, jpg, webp
    /// [default: from the --output file's extension]
    #[arg(short = 't', long = "to", value_name = "FORMAT", value_parser = parse_format)]
    pub to: Option<Format>,

    /// Output file, or a folder for the outputs: an existing one, or a path ending
    /// in a slash [default: next to each input]
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// For GIF, which has no partial transparency: pixels with an alpha below this
    /// (1-255) become transparent, and the rest opaque
    #[arg(
        long,
        value_name = "ALPHA",
        default_value_t = DEFAULT_ALPHA_THRESHOLD,
        value_parser = clap::value_parser!(u8).range(1..)
    )]
    pub alpha_threshold: u8,

    /// Overwrite existing files
    #[arg(short, long)]
    pub force: bool,

    /// Print errors only
    #[arg(short, long)]
    pub quiet: bool,

    /// List the formats imgconv can write
    #[arg(long, exclusive = true)]
    pub list_formats: bool,

    /// Launch the graphical interface
    #[arg(long, exclusive = true)]
    pub gui: bool,
}

fn parse_format(name: &str) -> Result<Format, String> {
    find_format(name).ok_or_else(|| "unknown format; run --list-formats to see them".to_owned())
}

/// Parse the arguments, not including the program name.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once(OsString::from("imgconv")).chain(args))
}

/// Run the command line; `launch_gui` starts the GUI and returns its exit code.
pub fn main(
    args: impl IntoIterator<Item = OsString>,
    launch_gui: impl FnOnce() -> ExitCode,
) -> ExitCode {
    match parse_args(args) {
        Ok(Cli { gui: true, .. }) => launch_gui(),
        Ok(cli) => run(&cli, &mut io::stdout().lock(), &mut io::stderr().lock()),
        // Help and version requests also arrive here; clap prints them to stdout
        // and gives them exit code 0, and real errors to stderr with exit code 2.
        Err(err) => {
            let _ = err.print();
            usage_exit_code(&err)
        }
    }
}

fn usage_exit_code(err: &clap::Error) -> ExitCode {
    ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2))
}

/// Carry out a parsed command line other than `--gui`.
///
/// Lists of converted files go to `out`; errors and warnings go to `err`. Returns 0
/// if every file was converted, 1 if any failed, and 2 for a usage error.
pub fn run(cli: &Cli, out: &mut impl Write, err: &mut impl Write) -> ExitCode {
    if cli.list_formats {
        return match list_formats(out) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    }
    let inputs: Vec<_> = cli.inputs.iter().flat_map(|i| expand_input(i)).collect();
    let plan = match Plan::new(cli, inputs.len()) {
        Ok(plan) => plan,
        Err(usage) => {
            let _ = write!(err, "{usage}");
            return usage_exit_code(&usage);
        }
    };
    if let Output::Dir(dir) = plan.output
        && let Err(e) = fs::create_dir_all(dir)
    {
        let _ = writeln!(err, "imgconv: {}: cannot create folder: {e}", dir.display());
        return ExitCode::FAILURE;
    }

    let mut written = HashSet::new();
    let mut failed = false;
    for (input, unmatched) in &inputs {
        let result = match unmatched {
            Some(message) => Err(message.clone()),
            None => plan.convert(input, &mut written),
        };
        match result {
            Ok(done) => {
                if !cli.quiet {
                    for loss in done.losses {
                        let _ = writeln!(err, "imgconv: {}: warning: {loss}", input.display());
                    }
                    let _ = writeln!(out, "{} -> {}", input.display(), done.dest.display());
                }
            }
            Err(message) => {
                failed = true;
                let _ = writeln!(err, "imgconv: {}: {message}", input.display());
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// An input path, and why it cannot be used if it is a pattern that failed to expand.
type Input = (PathBuf, Option<String>);

/// Expand `*` and `?` in an input to the matching files, sorted by name.
///
/// Windows shells pass wildcards on to the program. Unix shells expand them, so there
/// a wildcard that gets this far is part of a file name.
#[cfg(windows)]
fn expand_input(input: &Path) -> Vec<Input> {
    let text = input.to_string_lossy();
    // The `?` in the prefix of an extended-length path is not a wildcard, and `glob`
    // does not search such paths.
    if text.starts_with(r"\\?\") || !text.contains(['*', '?']) {
        return vec![(input.to_owned(), None)];
    }
    let failed = |message: String| vec![(input.to_owned(), Some(message))];
    // Only `*` and `?` are special: take brackets literally, and `**` as `*`.
    let mut pattern = String::new();
    for c in text.chars() {
        match c {
            '[' => pattern.push_str("[[]"),
            ']' => pattern.push_str("[]]"),
            '*' if pattern.ends_with('*') => {}
            _ => pattern.push(c),
        }
    }
    let options = glob::MatchOptions {
        case_sensitive: false,
        ..Default::default()
    };
    let paths = match glob::glob_with(&pattern, options) {
        Ok(paths) => paths,
        Err(e) => return failed(format!("invalid pattern: {e}")),
    };
    let found: Vec<Input> = paths
        .filter_map(|entry| match entry {
            Ok(path) => path.is_file().then_some((path, None)),
            Err(e) => Some((e.path().to_owned(), Some(e.error().to_string()))),
        })
        .collect();
    if found.is_empty() {
        return failed("no files match this pattern".to_owned());
    }
    found
}

#[cfg(not(windows))]
fn expand_input(input: &Path) -> Vec<Input> {
    vec![(input.to_owned(), None)]
}

fn list_formats(out: &mut impl Write) -> io::Result<()> {
    let yes_no = |b: bool| if b { "yes" } else { "no" };
    writeln!(
        out,
        "{:<14}{:<11}{:<14}ANIMATION",
        "FORMAT", "EXTENSION", "TRANSPARENCY"
    )?;
    for f in FORMATS {
        writeln!(
            out,
            "{:<14}{:<11}{:<14}{}",
            f.label,
            f.extension,
            yes_no(f.alpha),
            yes_no(f.animated)
        )?;
    }
    Ok(())
}

/// Where converted files go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Output<'a> {
    /// Next to each input, with the target format's extension.
    BesideInput,
    /// Into this folder, keeping each input's file stem.
    Dir(&'a Path),
    /// To exactly this file; there is only one input.
    File(&'a Path),
}

/// What to do with each input, worked out once from the command line.
#[derive(Debug)]
struct Plan<'a> {
    format: Format,
    output: Output<'a>,
    alpha_threshold: u8,
    force: bool,
}

/// A file converted successfully.
#[derive(Debug)]
struct Done {
    dest: PathBuf,
    losses: Vec<crate::convert::Loss>,
}

/// Whether a path names a folder: an existing one, or one written with a trailing
/// slash.
fn is_dir_path(path: &Path) -> bool {
    let text = path.as_os_str().to_string_lossy();
    path.is_dir() || text.ends_with('/') || text.ends_with(MAIN_SEPARATOR)
}

impl<'a> Plan<'a> {
    /// `input_count` is the number of inputs after expanding wildcards.
    fn new(cli: &'a Cli, input_count: usize) -> Result<Self, clap::Error> {
        let output = match &cli.output {
            None => Output::BesideInput,
            Some(path) if is_dir_path(path) => Output::Dir(path),
            Some(_) if input_count > 1 => {
                return Err(Cli::command().error(
                    ErrorKind::ArgumentConflict,
                    "--output must be a folder when converting several files; \
                     end it with a slash to create one",
                ));
            }
            Some(path) => Output::File(path),
        };
        let format = match (cli.to, output) {
            (Some(format), _) => format,
            (None, Output::File(path)) => format_for_path(path).ok_or_else(|| {
                Cli::command().error(
                    ErrorKind::InvalidValue,
                    format!(
                        "cannot tell the target format from '{}'; pass --to",
                        path.display()
                    ),
                )
            })?,
            (None, _) => {
                return Err(Cli::command().error(
                    ErrorKind::MissingRequiredArgument,
                    "no target format; pass --to, or an --output file name with an extension",
                ));
            }
        };
        Ok(Self {
            format,
            output,
            alpha_threshold: cli.alpha_threshold,
            force: cli.force,
        })
    }

    /// Where `input` is written to.
    fn dest(&self, input: &Path) -> Result<PathBuf, String> {
        let ext = self.format.extension;
        match self.output {
            Output::File(path) => Ok(path.to_owned()),
            Output::BesideInput => Ok(input.with_extension(ext)),
            Output::Dir(dir) => {
                let mut name = input.file_stem().ok_or("has no file name")?.to_os_string();
                name.push(".");
                name.push(ext);
                Ok(dir.join(name))
            }
        }
    }

    /// Convert one file. `written` holds the files this run has written so far, which
    /// are never overwritten, even with `--force`.
    fn convert(&self, input: &Path, written: &mut HashSet<PathBuf>) -> Result<Done, String> {
        let fmt = &self.format;
        let source = load_image(input).map_err(|e| e.to_string())?;
        if source.format == Some(fmt.format) {
            return Err(format!("is already {}", fmt.label));
        }
        let dest = self.dest(input)?;
        if written.contains(&dest) {
            return Err(format!(
                "{} was already written by this command",
                dest.display()
            ));
        }
        let exists = || {
            format!(
                "{} already exists; pass --force to overwrite it",
                dest.display()
            )
        };
        // Check before encoding, which can take long, and again when creating the file.
        if !self.force && dest.exists() {
            return Err(exists());
        }
        let bytes = encode(&source, fmt, self.alpha_threshold)
            .map_err(|e| format!("cannot convert: {e}"))?;
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .create_new(!self.force)
            .open(&dest)
            .map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => exists(),
                _ => format!("{}: {e}", dest.display()),
            })?;
        if let Err(e) = file.write_all(&bytes) {
            drop(file);
            let _ = fs::remove_file(&dest);
            return Err(format!("{}: {e}", dest.display()));
        }
        written.insert(dest.clone());
        Ok(Done {
            losses: losses(&source, fmt),
            dest,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
    use tempfile::{TempDir, tempdir};

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    /// Parse and run a command line, returning its exit code, stdout and stderr.
    fn run_args(list: &[&str]) -> (ExitCode, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = match parse_args(args(list)) {
            Ok(cli) => run(&cli, &mut out, &mut err),
            Err(e) => panic!("{list:?} did not parse: {e}"),
        };
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        (code, text(out), text(err))
    }

    /// A folder holding a 2x2 RGB `a.png`.
    fn with_png() -> (TempDir, PathBuf) {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a.png");
        RgbImage::from_pixel(2, 2, Rgb([10, 20, 30]))
            .save(&path)
            .unwrap();
        (dir, path)
    }

    fn s(path: &Path) -> &str {
        path.to_str().unwrap()
    }

    fn format_of(path: &Path) -> ImageFormat {
        image::ImageReader::open(path)
            .unwrap()
            .with_guessed_format()
            .unwrap()
            .format()
            .unwrap()
    }

    // --- parsing --------------------------------------------------------------------

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_inputs_and_options() {
        let cli = parse_args(args(&[
            "a.png", "b.gif", "-t", "JPEG", "-o", "out/", "-f", "-q",
        ]))
        .unwrap();
        assert_eq!(cli.inputs, [PathBuf::from("a.png"), PathBuf::from("b.gif")]);
        assert_eq!(cli.to, find_format("jpg"));
        assert_eq!(cli.output, Some(PathBuf::from("out/")));
        assert!(cli.force && cli.quiet && !cli.gui && !cli.list_formats);
        let long = parse_args(args(&["a.png", "--to=webp", "--output", "b", "--force"])).unwrap();
        assert_eq!(long.to, find_format("webp"));
        assert!(long.force && !long.quiet);
    }

    #[test]
    fn unknown_format_is_an_error() {
        let err = parse_args(args(&["a.png", "--to", "xyz"])).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ValueValidation);
        assert!(err.to_string().contains("--list-formats"));
    }

    #[test]
    fn no_arguments_shows_help_as_an_error() {
        let err = parse_args(args(&[])).unwrap_err();
        assert_eq!(
            err.kind(),
            ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        );
        assert_eq!(err.exit_code(), 2);
        assert_eq!(main(args(&[]), || unreachable!()), ExitCode::from(2));
    }

    #[test]
    fn options_without_inputs_are_an_error() {
        let err = parse_args(args(&["--to", "png"])).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::MissingRequiredArgument);
    }

    #[test]
    fn gui_flag_launches_gui() {
        let cli = parse_args(args(&["--gui"])).unwrap();
        assert!(cli.gui && cli.inputs.is_empty());
        let mut calls = 0;
        let code = main(args(&["--gui"]), || {
            calls += 1;
            ExitCode::from(7)
        });
        assert_eq!(code, ExitCode::from(7));
        assert_eq!(calls, 1);
    }

    #[test]
    fn gui_and_list_formats_stand_alone() {
        for list in [
            &["--gui", "a.png"][..],
            &["--list-formats", "a.png"],
            &["--gui", "--list-formats"],
        ] {
            let err = parse_args(args(list)).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::ArgumentConflict, "{list:?}");
        }
    }

    #[test]
    fn help_is_shown() {
        for flag in ["-h", "--help"] {
            let err = parse_args(args(&[flag])).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::DisplayHelp);
            assert_eq!(err.exit_code(), 0);
            let help = err.to_string();
            for text in ["--gui", "--to", "--output", "--force", "Examples:"] {
                assert!(help.contains(text), "{text}");
            }
        }
        assert_eq!(
            main(args(&["--help"]), || unreachable!()),
            ExitCode::SUCCESS
        );
    }

    #[test]
    fn version_is_shown() {
        let err = parse_args(args(&["--version"])).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::DisplayVersion);
        assert_eq!(
            main(args(&["--version"]), || unreachable!()),
            ExitCode::SUCCESS
        );
    }

    #[test]
    fn unknown_argument_is_an_error() {
        let err = parse_args(args(&["--bogus", "--gui"])).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::UnknownArgument);
        assert!(err.to_string().contains("--bogus"));
        assert_eq!(
            main(args(&["--bogus"]), || unreachable!()),
            ExitCode::from(2)
        );
    }

    // --- listing formats ------------------------------------------------------------

    #[test]
    fn lists_every_format() {
        let (code, out, err) = run_args(&["--list-formats"]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(err.is_empty());
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), FORMATS.len() + 1);
        assert!(lines[0].starts_with("FORMAT"));
        assert_eq!(
            lines[1].split_whitespace().collect::<Vec<_>>(),
            ["PNG", "png", "yes", "yes"]
        );
        for (line, f) in lines[1..].iter().zip(FORMATS) {
            assert!(line.starts_with(f.label), "{line}");
            assert!(line.contains(f.extension), "{line}");
        }
    }

    // --- usage errors from the plan -------------------------------------------------

    #[test]
    fn no_target_format_is_a_usage_error() {
        let (_dir, png) = with_png();
        let (code, out, err) = run_args(&[s(&png)]);
        assert_eq!(code, ExitCode::from(2));
        assert!(out.is_empty());
        assert!(err.contains("no target format"), "{err}");
    }

    #[test]
    fn output_folder_without_format_is_a_usage_error() {
        let (dir, png) = with_png();
        let (code, _, err) = run_args(&[s(&png), "-o", s(dir.path())]);
        assert_eq!(code, ExitCode::from(2));
        assert!(err.contains("no target format"), "{err}");
    }

    #[test]
    fn unknown_output_extension_is_a_usage_error() {
        let (dir, png) = with_png();
        let dest = dir.path().join("b.xyz");
        let (code, _, err) = run_args(&[s(&png), "-o", s(&dest)]);
        assert_eq!(code, ExitCode::from(2));
        assert!(err.contains("cannot tell the target format"), "{err}");
        assert!(!dest.exists());
    }

    #[test]
    fn several_inputs_need_an_output_folder() {
        let (dir, png) = with_png();
        let dest = dir.path().join("b.jpg");
        let (code, _, err) = run_args(&[s(&png), s(&png), "-o", s(&dest)]);
        assert_eq!(code, ExitCode::from(2));
        assert!(err.contains("must be a folder"), "{err}");
    }

    // --- converting -----------------------------------------------------------------

    #[test]
    fn converts_next_to_the_input() {
        let (dir, png) = with_png();
        let (code, out, err) = run_args(&[s(&png), "--to", "webp"]);
        let dest = dir.path().join("a.webp");
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert_eq!(out, format!("{} -> {}\n", png.display(), dest.display()));
        assert!(err.is_empty());
        assert_eq!(format_of(&dest), ImageFormat::WebP);
    }

    #[test]
    fn takes_the_format_from_the_output_file() {
        let (dir, png) = with_png();
        let dest = dir.path().join("thumb.JPG");
        let (code, out, _) = run_args(&[s(&png), "-o", s(&dest)]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(out.ends_with(&format!("{}\n", dest.display())));
        assert_eq!(format_of(&dest), ImageFormat::Jpeg);
    }

    #[test]
    fn to_wins_over_the_output_extension() {
        let (dir, png) = with_png();
        let dest = dir.path().join("b.jpg");
        let (code, _, _) = run_args(&[s(&png), "--to", "bmp", "-o", s(&dest)]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(format_of(&dest), ImageFormat::Bmp);
    }

    #[test]
    fn converts_into_an_existing_folder() {
        let (dir, png) = with_png();
        let gif = dir.path().join("b.c.gif");
        RgbImage::new(2, 2).save(&gif).unwrap();
        let out_dir = dir.path().join("out");
        fs::create_dir(&out_dir).unwrap();
        let (code, out, err) = run_args(&[s(&png), s(&gif), "-t", "bmp", "-o", s(&out_dir)]);
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert_eq!(out.lines().count(), 2);
        assert_eq!(format_of(&out_dir.join("a.bmp")), ImageFormat::Bmp);
        assert_eq!(format_of(&out_dir.join("b.c.bmp")), ImageFormat::Bmp);
    }

    #[test]
    fn creates_an_output_folder_ending_in_a_slash() {
        let (dir, png) = with_png();
        let out_dir = dir.path().join("new").join("out");
        let arg = format!("{}/", out_dir.display());
        let (code, _, err) = run_args(&[s(&png), "-t", "qoi", "-o", &arg]);
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert_eq!(format_of(&out_dir.join("a.qoi")), ImageFormat::Qoi);
    }

    #[test]
    fn reports_an_output_folder_that_cannot_be_created() {
        let (dir, png) = with_png();
        // A file is in the way of the folder.
        let arg = format!("{}/", png.join("out").display());
        let (code, out, err) = run_args(&[s(&png), "-t", "bmp", "-o", &arg]);
        assert_eq!(code, ExitCode::FAILURE);
        assert!(out.is_empty());
        assert!(err.contains("cannot create folder"), "{err}");
        assert!(!dir.path().join("a.bmp").exists());
    }

    #[test]
    fn does_not_overwrite_without_force() {
        let (dir, png) = with_png();
        let dest = dir.path().join("a.bmp");
        fs::write(&dest, b"keep").unwrap();
        let (code, out, err) = run_args(&[s(&png), "-t", "bmp"]);
        assert_eq!(code, ExitCode::FAILURE);
        assert!(out.is_empty());
        assert!(err.contains("already exists; pass --force"), "{err}");
        assert_eq!(fs::read(&dest).unwrap(), b"keep");

        let (code, _, _) = run_args(&[s(&png), "-t", "bmp", "--force"]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(format_of(&dest), ImageFormat::Bmp);
    }

    #[test]
    fn same_format_is_an_error() {
        let (dir, png) = with_png();
        let (code, _, err) = run_args(&[s(&png), "-t", "png", "-o", s(dir.path())]);
        assert_eq!(code, ExitCode::FAILURE);
        assert!(err.contains("is already PNG"), "{err}");
    }

    #[test]
    fn keeps_going_after_a_failure() {
        let (dir, png) = with_png();
        let missing = dir.path().join("missing.png");
        let junk = dir.path().join("junk.png");
        fs::write(&junk, b"not an image").unwrap();
        let (code, out, err) = run_args(&[s(&missing), s(&junk), s(&png), "-t", "tga"]);
        assert_eq!(code, ExitCode::FAILURE);
        assert_eq!(out.lines().count(), 1);
        let errors: Vec<&str> = err.lines().collect();
        assert_eq!(errors.len(), 2, "{err}");
        assert!(errors[0].starts_with(&format!("imgconv: {}: ", missing.display())));
        assert!(errors[1].starts_with(&format!("imgconv: {}: ", junk.display())));
        assert!(dir.path().join("a.tga").exists());
        assert!(!dir.path().join("junk.tga").exists());
    }

    #[test]
    fn never_overwrites_a_file_written_by_the_same_command() {
        let (dir, png) = with_png();
        let (code, out, err) = run_args(&[s(&png), s(&png), "-t", "bmp", "--force"]);
        assert_eq!(code, ExitCode::FAILURE);
        assert_eq!(out.lines().count(), 1);
        assert!(err.contains("already written by this command"), "{err}");
        assert!(dir.path().join("a.bmp").exists());
    }

    #[test]
    fn warns_about_lost_transparency() {
        let dir = tempdir().unwrap();
        let png = dir.path().join("t.png");
        RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 0]))
            .save(&png)
            .unwrap();
        let (code, out, err) = run_args(&[s(&png), "-t", "jpg"]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert_eq!(out.lines().count(), 1);
        assert!(err.contains("warning: transparency is not kept"), "{err}");

        let (code, out, err) = run_args(&[s(&png), "-t", "bmp", "-q"]);
        assert_eq!(code, ExitCode::SUCCESS);
        assert!(out.is_empty() && err.is_empty(), "{out}{err}");
    }

    #[test]
    fn alpha_threshold_option() {
        let threshold = |list: &[&str]| parse_args(args(list)).map(|cli| cli.alpha_threshold);
        assert_eq!(threshold(&["a.png"]).unwrap(), DEFAULT_ALPHA_THRESHOLD);
        assert_eq!(threshold(&["a.png", "--alpha-threshold=1"]).unwrap(), 1);
        for bad in ["0", "256", "-1", "x"] {
            let arg = format!("--alpha-threshold={bad}");
            let err = threshold(&["a.png", &arg]).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::ValueValidation, "{bad}");
        }
    }

    #[test]
    fn alpha_threshold_applies_to_gif() {
        let dir = tempdir().unwrap();
        let png = dir.path().join("t.png");
        RgbaImage::from_pixel(2, 2, Rgba([255, 0, 0, 100]))
            .save(&png)
            .unwrap();
        for (threshold, alpha) in [("100", 255), ("101", 0)] {
            let (code, _, err) =
                run_args(&[s(&png), "-t", "gif", "-f", "--alpha-threshold", threshold]);
            assert_eq!(code, ExitCode::SUCCESS);
            assert!(err.contains("warning: partial transparency"), "{err}");
            let out = image::open(dir.path().join("t.gif")).unwrap().to_rgba8();
            assert_eq!(out.get_pixel(0, 0)[3], alpha, "{threshold}");
        }
    }

    #[test]
    fn quiet_still_prints_errors() {
        let (dir, _) = with_png();
        let missing = dir.path().join("missing.png");
        let (code, out, err) = run_args(&[s(&missing), "-t", "bmp", "-q"]);
        assert_eq!(code, ExitCode::FAILURE);
        assert!(out.is_empty());
        assert!(err.contains("missing.png"), "{err}");
    }

    // --- wildcards ------------------------------------------------------------------

    /// A folder holding a 2x2 image under each name.
    #[cfg(windows)]
    fn with_images(names: &[&str]) -> TempDir {
        let dir = tempdir().unwrap();
        for name in names {
            RgbImage::new(2, 2).save(dir.path().join(name)).unwrap();
        }
        dir
    }

    /// The file names `pattern` expands to in `dir`; panics if it fails to expand.
    #[cfg(windows)]
    fn expanded(dir: &Path, pattern: &str) -> Vec<String> {
        expand_input(&dir.join(pattern))
            .into_iter()
            .map(|(path, error)| {
                assert_eq!(error, None, "{pattern}");
                path.file_name().unwrap().to_str().unwrap().to_owned()
            })
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn wildcards_expand_to_sorted_files() {
        let dir = with_images(&["b.png", "a10.png", "a1.PNG", "c.bmp"]);
        fs::create_dir(dir.path().join("folder.png")).unwrap();
        let all = ["a1.PNG", "a10.png", "b.png"];
        for pattern in ["*.png", "*.PNG", "**.png"] {
            assert_eq!(expanded(dir.path(), pattern), all, "{pattern}");
        }
        assert_eq!(expanded(dir.path(), "?.png"), ["b.png"]);
        assert_eq!(expanded(dir.path(), "a?.*"), ["a1.PNG"]);
    }

    #[cfg(windows)]
    #[test]
    fn wildcards_work_in_folder_names() {
        let dir = tempdir().unwrap();
        for name in ["x1", "x2", "y"] {
            fs::create_dir(dir.path().join(name)).unwrap();
            fs::write(dir.path().join(name).join("a.png"), b"").unwrap();
        }
        let found = expand_input(&dir.path().join("x*/a.png"));
        let expected = ["x1", "x2"].map(|d| (dir.path().join(d).join("a.png"), None));
        assert_eq!(found, expected);
    }

    #[cfg(windows)]
    #[test]
    fn brackets_are_literal() {
        let dir = with_images(&["a[1].png", "a[1]b.png", "a1.png"]);
        assert_eq!(expanded(dir.path(), "a[1].png"), ["a[1].png"]);
        assert_eq!(expanded(dir.path(), "a[1]*"), ["a[1].png", "a[1]b.png"]);
        let (code, _, err) = run_args(&[s(&dir.path().join("a[1].png")), "-t", "bmp"]);
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert!(dir.path().join("a[1].bmp").exists());
    }

    #[cfg(windows)]
    #[test]
    fn extended_length_paths_are_not_patterns() {
        let (dir, png) = with_png();
        let input = format!(r"\\?\{}", png.display());
        let (code, _, err) = run_args(&[&input, "-t", "bmp"]);
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        assert!(dir.path().join("a.bmp").exists());
    }

    #[cfg(windows)]
    #[test]
    fn converts_files_matching_a_wildcard() {
        let dir = with_images(&["b.png", "a.png"]);
        let pattern = dir.path().join("*.png");
        let out_arg = format!("{}/", dir.path().join("out").display());
        let (code, out, err) = run_args(&[s(&pattern), "-t", "bmp", "-o", &out_arg]);
        assert_eq!(code, ExitCode::SUCCESS, "{err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with(s(&dir.path().join("a.png"))), "{out}");
        assert!(lines[1].starts_with(s(&dir.path().join("b.png"))), "{out}");

        // Several matches count as several inputs.
        let file = dir.path().join("one.bmp");
        let (code, _, err) = run_args(&[s(&pattern), "-o", s(&file)]);
        assert_eq!(code, ExitCode::from(2));
        assert!(err.contains("must be a folder"), "{err}");
    }

    #[cfg(windows)]
    #[test]
    fn wildcard_without_matches_is_an_error() {
        let (dir, png) = with_png();
        let pattern = dir.path().join("*.tga");
        let (code, out, err) = run_args(&[s(&pattern), s(&png), "-t", "bmp"]);
        assert_eq!(code, ExitCode::FAILURE);
        let expected = format!(
            "imgconv: {}: no files match this pattern\n",
            pattern.display()
        );
        assert_eq!(err, expected);
        // Other inputs are still converted.
        assert_eq!(out.lines().count(), 1);
    }

    #[cfg(not(windows))]
    #[test]
    fn wildcards_are_left_to_the_shell() {
        let dir = tempdir().unwrap();
        for name in ["*.png", "a.png"] {
            fs::write(dir.path().join(name), b"").unwrap();
        }
        let input = dir.path().join("*.png");
        assert_eq!(expand_input(&input), [(input, None)]);
    }

    #[test]
    fn output_paths() {
        let fmt = find_format("webp").unwrap();
        let plan = |output| Plan {
            format: fmt,
            output,
            alpha_threshold: DEFAULT_ALPHA_THRESHOLD,
            force: false,
        };
        let input = Path::new("in/a.b.png");
        assert_eq!(
            plan(Output::BesideInput).dest(input).unwrap(),
            Path::new("in/a.b.webp")
        );
        assert_eq!(
            plan(Output::Dir(Path::new("out"))).dest(input).unwrap(),
            Path::new("out").join("a.b.webp")
        );
        assert_eq!(
            plan(Output::File(Path::new("x.jpg"))).dest(input).unwrap(),
            Path::new("x.jpg")
        );
        assert!(
            plan(Output::Dir(Path::new("out")))
                .dest(Path::new(".."))
                .is_err()
        );
    }

    #[test]
    fn folder_paths() {
        let dir = tempdir().unwrap();
        assert!(is_dir_path(dir.path()));
        assert!(is_dir_path(Path::new("not-there/")));
        assert!(!is_dir_path(Path::new("not-there")));
        assert!(!is_dir_path(&dir.path().join("a.png")));
    }
}

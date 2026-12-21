//! Command-line entry point.

use std::ffi::OsString;
use std::process::ExitCode;

pub const USAGE: &str = "usage: imgconv [-h] [--gui]";

pub const HELP: &str = "\
usage: imgconv [-h] [--gui]

Convert image files between formats.

options:
  -h, --help  show this help message and exit
  --gui       launch the graphical interface";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// Run the CLI, or the GUI if `gui` is set.
    Run { gui: bool },
    /// Print the help text.
    Help,
}

/// Parse the arguments, not including the program name.
///
/// Returns the unrecognised arguments as an error.
pub fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command, Vec<OsString>> {
    let mut gui = false;
    let mut unknown = Vec::new();
    for arg in args {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("--gui") => gui = true,
            _ => unknown.push(arg),
        }
    }
    if unknown.is_empty() {
        Ok(Command::Run { gui })
    } else {
        Err(unknown)
    }
}

/// The message for unrecognised arguments.
pub fn unknown_args_message(unknown: &[OsString]) -> String {
    let args: Vec<_> = unknown.iter().map(|arg| arg.to_string_lossy()).collect();
    format!(
        "{USAGE}\nimgconv: error: unrecognized arguments: {}",
        args.join(" ")
    )
}

/// Run the command line; `launch_gui` starts the GUI and returns its exit code.
pub fn main(
    args: impl IntoIterator<Item = OsString>,
    launch_gui: impl FnOnce() -> ExitCode,
) -> ExitCode {
    match parse_args(args) {
        Ok(Command::Help) => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        Ok(Command::Run { gui: true }) => launch_gui(),
        Ok(Command::Run { gui: false }) => {
            println!("Hello, world!");
            ExitCode::SUCCESS
        }
        Err(unknown) => {
            eprintln!("{}", unknown_args_message(&unknown));
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn no_arguments_runs_cli() {
        assert_eq!(parse_args(args(&[])), Ok(Command::Run { gui: false }));
        assert_eq!(main(args(&[]), || unreachable!()), ExitCode::SUCCESS);
    }

    #[test]
    fn gui_flag_launches_gui() {
        assert_eq!(parse_args(args(&["--gui"])), Ok(Command::Run { gui: true }));
        let mut calls = 0;
        let code = main(args(&["--gui"]), || {
            calls += 1;
            ExitCode::from(7)
        });
        assert_eq!(code, ExitCode::from(7));
        assert_eq!(calls, 1);
    }

    #[test]
    fn help_wins() {
        for flag in ["-h", "--help"] {
            assert_eq!(parse_args(args(&["--bogus", flag])), Ok(Command::Help));
        }
        assert_eq!(
            main(args(&["--help"]), || unreachable!()),
            ExitCode::SUCCESS
        );
        assert!(HELP.contains("--gui"));
    }

    #[test]
    fn unknown_argument_is_an_error() {
        let unknown = parse_args(args(&["--bogus", "--gui", "x"])).unwrap_err();
        assert_eq!(unknown, args(&["--bogus", "x"]));
        assert!(unknown_args_message(&unknown).ends_with("unrecognized arguments: --bogus x"));
        assert_eq!(
            main(args(&["--bogus"]), || unreachable!()),
            ExitCode::from(2)
        );
    }
}

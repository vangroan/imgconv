//! Command-line entry point.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::Parser;

/// Convert image files between formats.
#[derive(Debug, PartialEq, Eq, Parser)]
#[command(name = "imgconv", version)]
pub struct Cli {
    /// Launch the graphical interface
    #[arg(long)]
    pub gui: bool,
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
        Ok(Cli { gui: true }) => launch_gui(),
        Ok(Cli { gui: false }) => {
            println!("Hello, world!");
            ExitCode::SUCCESS
        }
        // Help and version requests also arrive here; clap prints them to stdout
        // and gives them exit code 0, and real errors to stderr with exit code 2.
        Err(err) => {
            let _ = err.print();
            ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    use clap::error::ErrorKind;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn no_arguments_runs_cli() {
        assert_eq!(parse_args(args(&[])).unwrap(), Cli { gui: false });
        assert_eq!(main(args(&[]), || unreachable!()), ExitCode::SUCCESS);
    }

    #[test]
    fn gui_flag_launches_gui() {
        assert_eq!(parse_args(args(&["--gui"])).unwrap(), Cli { gui: true });
        let mut calls = 0;
        let code = main(args(&["--gui"]), || {
            calls += 1;
            ExitCode::from(7)
        });
        assert_eq!(code, ExitCode::from(7));
        assert_eq!(calls, 1);
    }

    #[test]
    fn help_is_shown() {
        for flag in ["-h", "--help"] {
            let err = parse_args(args(&[flag])).unwrap_err();
            assert_eq!(err.kind(), ErrorKind::DisplayHelp);
            assert_eq!(err.exit_code(), 0);
            assert!(err.to_string().contains("--gui"));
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
}

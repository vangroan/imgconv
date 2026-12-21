use std::process::ExitCode;

fn main() -> ExitCode {
    imgconv::cli::main(std::env::args_os().skip(1), imgconv::gui::main)
}

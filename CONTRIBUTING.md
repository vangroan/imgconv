# Contributing to imgconv

Thanks for your interest in imgconv. External pull requests are welcome.

## Development setup

You need a stable Rust toolchain (install via [rustup](https://rustup.rs/)). Clone your fork, then:

```sh
cargo build
cargo run -- --help
```

For architecture and project conventions, see [CLAUDE.md](CLAUDE.md) — it documents how the codebase is organized and is the best starting point before making changes.

## Before opening a pull request

Run the full local gate and make sure everything passes:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- Keep each pull request focused on one change.
- Add or update tests for behavior changes.
- Update the README or other docs when CLI flags, supported formats, or usage change.
- Note in the pull request what you tested, and honestly mention anything you could not run (for example GUI behavior on another platform).

## Reporting bugs and requesting features

Search existing issues first. For bugs, include your operating system, the imgconv version, the input format and command or GUI steps, and what you expected versus what happened. Do not attach private images; a small generated sample that reproduces the problem is ideal.

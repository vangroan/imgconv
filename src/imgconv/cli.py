"""Command-line entry point."""

import argparse
from collections.abc import Sequence


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="imgconv",
        description="Convert image files between formats.",
    )
    parser.add_argument(
        "--gui",
        action="store_true",
        help="launch the graphical interface",
    )
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = build_parser().parse_args(argv)

    if args.gui:
        from imgconv.gui import main as gui_main

        return gui_main()

    print("Hello, world!")
    return 0

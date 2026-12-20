# imgconv

GUI and CLI app that converts image files between formats.

## Stack

- Python 3.14, managed with `uv` (src layout, `uv_build` backend).
- GUI: standard library `tkinter` (use `ttk` widgets).
- CLI: standard library `argparse`.
- Lint/format: `ruff`. Type check: `ty`. Config lives in `pyproject.toml`.

## Layout

- `src/imgconv/cli.py` — CLI entry point (`imgconv` script); `--gui` launches the GUI.
- `src/imgconv/gui.py` — tkinter app (`imgconv-gui` gui-script, no console on Windows).
- `src/imgconv/__main__.py` — enables `python -m imgconv`.

## Commands

```sh
uv sync                 # install deps
uv run imgconv          # run CLI
uv run imgconv --gui    # run GUI
uv run ruff format .    # format
uv run ruff check .     # lint (add --fix to autofix)
uv run ty check         # type check
```

## Conventions

- Run `ruff format`, `ruff check` and `ty check` before committing; all must pass.
- Prefer the standard library; add third-party dependencies with `uv add` only when needed.
- Keep conversion logic independent of the GUI/CLI so both front ends share it.
- Full type hints on all functions.

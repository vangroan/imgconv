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
uv run pytest --cov     # run tests with coverage

# dependency freshness (libyears behind), from the locked versions
uv export --format requirements-txt --no-hashes --all-groups -q -o .scratch/requirements.txt
uv run libyear text --sort .scratch/requirements.txt
```

`libyear` comes from `pylibyear` (the original `libyear` package is unmaintained). Its
`toml` command ignores `>=` minimums, so always measure the exported lock as above.

## Conventions

- Run `ruff format`, `ruff check`, `ty check` and `pytest` before committing; all must pass.
  CI (`.github/workflows/ci.yml`, Ubuntu) runs them on every PR and on pushes to `main`,
  plus `libyear`, which only warns.
- Unit tests live in `tests/`. Coverage must stay at 100% (`fail_under`). Code that cannot
  run in CI, such as the tkinter window (no display), is excluded where it is defined with
  `# pragma: no cover - <reason>`; pure helpers in `gui.py` are still tested.
- Prefer the standard library; add third-party dependencies with `uv add` only when needed.
- Keep conversion logic independent of the GUI/CLI so both front ends share it.
- Full type hints on all functions.

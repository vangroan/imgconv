"""Tests for imgconv.cli."""

import pytest

from imgconv import cli, gui


def test_main_without_arguments(capsys: pytest.CaptureFixture[str]) -> None:
    assert cli.main([]) == 0
    assert capsys.readouterr().out.strip() == "Hello, world!"


def test_gui_flag_launches_gui(monkeypatch: pytest.MonkeyPatch) -> None:
    calls: list[bool] = []

    def fake_gui_main() -> int:
        calls.append(True)
        return 7

    monkeypatch.setattr(gui, "main", fake_gui_main)
    assert cli.main(["--gui"]) == 7
    assert calls == [True]


def test_help_exits_cleanly(capsys: pytest.CaptureFixture[str]) -> None:
    with pytest.raises(SystemExit) as excinfo:
        cli.main(["--help"])
    assert excinfo.value.code == 0
    assert "--gui" in capsys.readouterr().out


def test_unknown_argument_is_an_error() -> None:
    with pytest.raises(SystemExit) as excinfo:
        cli.main(["--bogus"])
    assert excinfo.value.code == 2


def test_parser_defaults() -> None:
    assert cli.build_parser().parse_args([]).gui is False

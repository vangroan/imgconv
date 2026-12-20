"""Tests for ``python -m imgconv``."""

import runpy
import sys

import pytest


def test_python_dash_m_runs_cli(
    monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.setattr(sys, "argv", ["imgconv"])
    with pytest.raises(SystemExit) as excinfo:
        runpy.run_module("imgconv", run_name="__main__")
    assert excinfo.value.code == 0
    assert capsys.readouterr().out.strip() == "Hello, world!"

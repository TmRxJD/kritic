"""Fixtures shared by tests that launch the real Kritic binary."""

import os
from pathlib import Path
from shutil import copyfile

import pytest


@pytest.fixture
def bind_kritic_home(tmp_path, monkeypatch):
    """Keep native state isolated while retaining the explicit companion authority."""
    def bind():
        configured_home = os.environ.get("KRITIC_HOME")
        if not configured_home:
            pytest.fail("Set KRITIC_HOME to a compatible Kritic companion test home")
        manifest = Path(configured_home) / "companions.json"
        if not manifest.is_file():
            pytest.fail(f"Required fixture is missing: {manifest}")
        isolated_home = tmp_path / "kritic"
        isolated_home.mkdir()
        copyfile(manifest, isolated_home / "companions.json")
        monkeypatch.setenv("KRITIC_HOME", str(isolated_home))

    return bind

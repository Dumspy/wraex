#!/usr/bin/env python3
"""Tests for the release packager (`tools/package/package.py`).

They pin the two things a release depends on and nothing else in the tree checks: the
staged directory (what the zip holds, and what the launcher unpacks) and the uninstaller
file list, which must be rooted in the same `app-<version>\\` directory the setup
installs into. The vendored `assets/<game>` trees are replaced with a tiny fake, so the
tests run on a bare checkout without the references:

    python3 -m unittest discover -s tools/package -p 'test_*.py'
"""

from __future__ import annotations

import contextlib
import io
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import package  # noqa: E402  (the module under test sits beside this file)

WINDOWS = "x86_64-pc-windows-msvc"
LINUX = "x86_64-unknown-linux-gnu"
VERSION = "1.2.3"


def write(path: Path, data: bytes = b"x") -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def fake_game(root: Path, game: str) -> Path:
    """The files `copy()` and `write_licences()` expect of a vendored `assets/<game>`."""
    assets = root / game
    for name in package.DATA_FILES:
        write(assets / "data" / "en" / name)
    write(assets / "images" / "panel.png")
    write(assets / "icon.png")
    write(assets / "LICENSE", b"licence")
    write(assets / "SOURCE", b"https://example.invalid/repo 0123456789abcdef\n")
    return assets


class StagingTest(unittest.TestCase):
    """`main()` on a fake reference, with prebuilt binaries."""

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory(prefix="wraex-package-test-")
        root = Path(self.temporary.name)
        self.output = root / "dist"
        self.binary = root / "built" / "wraex"
        self.launcher = root / "built" / "wraex-launcher"
        write(self.binary, b"app")
        write(self.launcher, b"launcher")
        # `copy()`, `write_licences()` and `notices()` read the repository's vendored
        # assets/ trees; only the Wraex licence and the fonts are the real ones.
        self.games = mock.patch.object(
            package,
            "GAMES",
            {"poe1": fake_game(root, "poe1"), "poe2": fake_game(root, "poe2")},
        )
        self.games.start()

    def tearDown(self) -> None:
        self.games.stop()
        self.temporary.cleanup()

    def run_package(self, target: str, *extra: str) -> Path:
        argv = [
            "package.py",
            "--version", VERSION,
            "--target", target,
            "--out", str(self.output),
            "--no-build",
            "--binary", str(self.binary),
            *extra,
        ]
        # The packager prints its staging summary; keep the test output for failures.
        with mock.patch.object(sys, "argv", argv), contextlib.redirect_stdout(io.StringIO()):
            package.main()
        return self.output / f"wraex-{VERSION}-{target}"

    def test_windows_stage_puts_the_launcher_beside_the_app(self) -> None:
        stage = self.run_package(WINDOWS, "--launcher-binary", str(self.launcher), "--archive", "zip")

        self.assertEqual(
            sorted(path.name for path in stage.iterdir()),
            ["assets", "licences", "wraex-launcher.exe", "wraex.exe"],
        )
        self.assertEqual((stage / "wraex.exe").read_bytes(), b"app")
        self.assertEqual((stage / "wraex-launcher.exe").read_bytes(), b"launcher")

        # Exactly what the launcher unpacks: the two executables and the data they read.
        with zipfile.ZipFile(self.output / f"wraex-{VERSION}-{WINDOWS}.zip") as archive:
            names = set(archive.namelist())
        prefix = f"wraex-{VERSION}-{WINDOWS}/"
        self.assertIn(prefix + "wraex.exe", names)
        self.assertIn(prefix + "wraex-launcher.exe", names)
        self.assertIn(prefix + "assets/poe1/icon.png", names)
        self.assertIn(prefix + "licences/NOTICES.md", names)
        self.assertIn(prefix + "licences/AWAKENED-POE-TRADE-LICENSE", names)
        # The vendoring metadata stays in the repository; only data and images ship.
        self.assertNotIn(prefix + "assets/poe1/LICENSE", names)
        self.assertNotIn(prefix + "assets/poe1/SOURCE", names)

    def test_notices_record_the_vendored_commit(self) -> None:
        stage = self.run_package(LINUX)

        notices = (stage / "licences" / "NOTICES.md").read_text(encoding="utf-8")
        # `SOURCE`'s full sha, shortened the way `git rev-parse --short` prints it.
        self.assertEqual(notices.count("@ `0123456`"), 2)
        self.assertNotIn("0123456789abcdef", notices)

    def test_linux_stage_has_no_launcher(self) -> None:
        stage = self.run_package(LINUX)

        self.assertEqual(sorted(path.name for path in stage.iterdir()), ["assets", "licences", "wraex"])
        self.assertEqual((stage / "wraex").read_bytes(), b"app")

    def test_launcher_binary_is_windows_only(self) -> None:
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            self.run_package(LINUX, "--launcher-binary", str(self.launcher))

    def test_windows_needs_a_launcher_binary_without_cargo(self) -> None:
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            self.run_package(WINDOWS)


class UninstallListTest(unittest.TestCase):
    def test_paths_are_rooted_in_the_versioned_app_directory(self) -> None:
        with tempfile.TemporaryDirectory(prefix="wraex-uninstall-test-") as temporary:
            stage = Path(temporary) / "stage"
            write(stage / "assets" / "poe1" / "icon.png")
            write(stage / "licences" / "NOTICES.md")
            output = Path(temporary) / "remove-files.nsh"
            package.write_uninstall_list(stage, output)
            lines = output.read_text(encoding="utf-8").splitlines()

        self.assertIn(r'Delete "$INSTDIR\app-${VERSION}\licences\NOTICES.md"', lines)
        self.assertIn(r'Delete "$INSTDIR\app-${VERSION}\assets\poe1\icon.png"', lines)
        self.assertIn(r'RMDir "$INSTDIR\app-${VERSION}\assets\poe1"', lines)
        # Deepest first, so every RMDir below a file sees an empty directory.
        self.assertEqual(lines[-1], r'RMDir "$INSTDIR\app-${VERSION}\assets"')
        # `${VERSION}` stays a define: installer.nsi installs into that same directory.
        self.assertTrue(all(line.split(' "', 1)[1].startswith("$INSTDIR\\app-${VERSION}\\") for line in lines))


if __name__ == "__main__":
    unittest.main()

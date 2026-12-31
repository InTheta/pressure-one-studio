# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Negative controls. No program in a rejected distribution should be launched."""
import json
import subprocess
import sys
import tempfile
import unittest
import wave
import zipfile
from pathlib import Path

import run


class Controls(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name).resolve()

    def rejected(self, package, expected, *flags):
        out = self.root / "out"
        result = subprocess.run([sys.executable, run.__file__, "--package", package, "--out", out,
                                 "--only", "music,secrets", *flags], capture_output=True, timeout=60)
        self.assertEqual(result.returncode, 1)
        rows = json.loads((out / "report.json").read_bytes())["stages"]
        self.assertEqual([r["status"] for r in rows], ["fail", "skipped", "skipped"])
        self.assertIn(expected, rows[0]["reason"])

    def test_missing_editor(self):
        folder = self.root / "empty"
        folder.mkdir()
        self.rejected(folder, "expected one Pressure")

    def test_archive_escape(self):
        archive = self.root / "escape.zip"
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr("../outside", "no")
        self.rejected(archive, "unsafe package path")

    def test_wrong_hash(self):
        bad = self.root / "corrupt.zip"
        bad.write_bytes(b"changed")
        self.rejected(bad, "SHA-256 mismatch", "--sha256", "0" * 64)

    def test_bad_binary(self):
        folder = self.root / "broken"
        folder.mkdir()
        for name in ("LICENSE", "NOTICE", "notices", "faust", "Pressure" + run.EXE):
            (folder / name).write_bytes(b"damaged")
            (folder / name).chmod(0o700)
        self.rejected(folder, "PE" if run.WIN else "CalledProcessError" if run.MAC else "ELF")

    def test_secret_in_copy(self):
        suite = run.Suite(None, self.root)
        suite.cli = Path(sys.executable)
        (suite.work / "leak.p1copy").write_bytes(b"x" * (2**20 - 8) + suite.key.encode("utf-16le"))
        with self.assertRaisesRegex(run.Failure, "canary exposed"):
            suite.secrets()

    def test_audio_oracles(self):
        def write(name, level, frames=128):
            path = self.root / name
            with wave.open(str(path), "wb") as f:
                f.setparams((1, 2, 48000, 0, "NONE", ""))
                f.writeframes(level.to_bytes(2, "little") * frames)
            return path

        source = write("source", 4000)
        stem = write("stem", 1000)
        self.assertEqual(run.residual(source, [stem] * 4), 0)
        self.assertGreater(run.residual(source, [source] * 4), .25)
        with self.assertRaisesRegex(run.Failure, "silent"):
            run.audio(write("silent", 0))
        with self.assertRaisesRegex(run.Failure, "frame count"):
            run.residual(source, [stem] * 3 + [write("short", 1000, 100)])


if __name__ == "__main__":
    unittest.main()

#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Offline fixture checks. No executables are launched and no credentials are used."""
from pathlib import Path
import plistlib
import runpy
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile

pkg = runpy.run_path(str(Path(__file__).with_name("unix-package.py")))
bins = pkg["BINS"]


class Packaging(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.candidate = self.root / "candidate"
        self.candidate.mkdir()
        self.source = self.root / "source.zip"
        with ZipFile(self.source, "w") as archive:
            for name in ("Cargo.toml", "Cargo.lock", "pressure-runtime/Cargo.toml",
                         "pressure-runtime/Cargo.lock", "LICENSE", "NOTICE", "ATTRIBUTION.md",
                         "third_party/faust-libraries/all.lib", "devices/fm-synth/LICENSE-APACHE",
                         "crates/stretch/LICENSE-signalsmith.txt"):
                archive.writestr(name, name)

    def fixtures(self, system, arch):
        header = bytearray(64)
        cpu = pkg["CPU"][system][arch]
        if system == "linux":
            header[:7] = b"\x7fELF\x02\x01\x01"
            header[16:20] = b"\x03\x00" + cpu.to_bytes(2, "little")
        else:
            header[:8] = b"\xcf\xfa\xed\xfe" + cpu.to_bytes(4, "little")
            header[12] = 2
        for name in bins:
            (self.candidate / name).write_bytes(header)

    def stage(self, system, arch):
        app = self.root / (system + arch)
        with ZipFile(self.source) as archive:
            pkg["stage"](self.candidate, app, system, arch, "1.2.3", archive)
        return app

    def test_layout(self):
        (self.candidate / ".env").write_text("excluded")
        for system in pkg["CPU"]:
            for arch in pkg["CPU"][system]:
                self.fixtures(system, arch)
                app = self.stage(system, arch)
                mac = system == "macos"
                folder = app / "Contents/MacOS" if mac else app
                data = app / "Contents/Resources" if mac else app
                for name in ("Pressure", *bins[1:]):
                    self.assertTrue((folder / name).is_file())
                self.assertFalse((folder / ".env").exists())
                for name in ("faust/all.lib", "LICENSE", "NOTICE", "notices/devices/fm-synth/LICENSE-APACHE"):
                    self.assertTrue((data / name).is_file())
                if mac:
                    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
                    self.assertEqual(info["CFBundleExecutable"], "Pressure")

    def test_reject_mismatch_and_missing(self):
        self.fixtures("linux", "arm64")
        for platform, arch in (("linux", "x86_64"), ("macos", "arm64")):
            with self.assertRaises(ValueError):
                self.stage(platform, arch)
        (self.candidate / "pressure-runtime").unlink()
        with self.assertRaises(ValueError):
            self.stage("linux", "arm64")

    def test_mac_sign_order(self):
        self.fixtures("macos", "arm64")
        app = self.stage("macos", "arm64")
        with patch("subprocess.run") as run:
            pkg["sign_mac"](app, "Developer ID Application: Fixture")
            signed = [c.args[0][-1].name for c in run.call_args_list if "--sign" in c.args[0]]
            self.assertEqual(signed, [*bins[1:], app.name])
            self.assertIn("--verify", run.call_args.args[0])


if __name__ == "__main__":
    unittest.main()

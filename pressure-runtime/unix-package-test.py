#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Offline fixture checks. No executables are launched and no credentials are used."""
from pathlib import Path
import plistlib
import shutil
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
            mark = Path(__file__).resolve().parents[1] / "assets/pressure-one/mark.png"
            archive.write(mark, "assets/pressure-one/mark.png")
            for name in ("Cargo.toml", "Cargo.lock", "pressure-runtime/Cargo.toml",
                         "crates/child/Cargo.toml", "crates/child/src/lib.rs",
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
                    icon = (data / info["CFBundleIconFile"]).read_bytes()
                    self.assertEqual(icon[:4], b"icns")
                    self.assertEqual(int.from_bytes(icon[4:8], "big"), len(icon))
                    self.assertEqual(icon[8:12], b"ic09")
                    self.assertEqual(icon[32:40], (512).to_bytes(4, "big") * 2)
                else:
                    self.assertEqual((data / "pressure-one.png").read_bytes()[1:4], b"PNG")

    def test_reject_mismatch_and_missing(self):
        self.fixtures("linux", "arm64")
        for platform, arch in (("linux", "x86_64"), ("macos", "arm64")):
            with self.assertRaises(ValueError):
                self.stage(platform, arch)
        (self.candidate / "pressure-runtime").unlink()
        with self.assertRaises(ValueError):
            self.stage("linux", "arm64")

    def test_debian_layout_and_signing(self):
        self.fixtures("linux", "x86_64")
        root = pkg["installer_root"](self.stage("linux", "x86_64"), False, "x86_64", "1.2.3")
        self.assertIn("Architecture: amd64", (root / "DEBIAN/control").read_text())
        self.assertIn('exec /usr/lib/pressure-one/Pressure "$@"', (root / "usr/bin/pressure-one").read_text())
        self.assertTrue((root / "usr/share/applications/pressure-one.desktop").is_file())
        for name in ("Pressure", *bins[1:]):
            self.assertTrue((root / "usr/lib/pressure-one" / name).is_file())

        def simulate(args, check):
            if "--extract" in args:
                shutil.copytree(root / "usr", args[-1] / "usr")

        with patch("subprocess.run", side_effect=simulate) as run:
            pkg["build_installer"](root, False, "1.2.3", self.root / "test.deb", "A" * 40)
            calls = [c.args[0] for c in run.call_args_list]
            self.assertEqual([c[0] for c in calls], ["dpkg-deb"] * 3 + ["gpg"] * 2)
            self.assertIn("--root-owner-group", calls[0])
            self.assertIn("--detach-sign", calls[-2])
            self.assertIn("--verify", calls[-1])

    def test_mac_installer_layout_and_missing_payload(self):
        self.fixtures("macos", "arm64")
        root = pkg["installer_root"](self.stage("macos", "arm64"), True, "arm64", "1.2.3")
        folder = root / "Applications/Pressure One.app/Contents/MacOS"
        self.assertEqual({p.name for p in folder.iterdir()}, {"Pressure", *bins[1:]})
        payload = "\n".join("./" + p.relative_to(root).as_posix() for p in folder.iterdir())
        args = (root, True, "1.2.3", self.root / "test.pkg", "Developer ID Installer: Fixture")
        with patch("subprocess.run") as run, patch("subprocess.check_output", return_value=payload) as listing:
            pkg["build_installer"](*args)
            self.assertEqual([c.args[0][0] for c in run.call_args_list], ["pkgbuild", "productsign", "pkgutil"])
            self.assertIn("--check-signature", run.call_args.args[0])
            listing.return_value = ""
            with self.assertRaisesRegex(ValueError, "Missing installer executable"):
                pkg["build_installer"](*args)

    def test_installer_identity_required(self):
        with self.assertRaisesRegex(ValueError, "Developer ID Installer"):
            pkg["package"]("macos", "arm64", "1.2.3", self.candidate, self.root / "out",
                           "Developer ID Application: Fixture", True)
        self.assertFalse((self.root / "out").exists())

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

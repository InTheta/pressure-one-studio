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

    def distribution(self, folder):
        import shutil
        base = folder / "Pressure One.app/Contents/MacOS" if run.MAC else folder
        resources = base.parent / "Resources" if run.MAC else folder
        base.mkdir(parents=True)
        resources.mkdir(parents=True, exist_ok=True)
        for name in ("LICENSE", "NOTICE", "notices/LICENSE", "faust/stdfaust.lib"):
            path = resources / name
            path.parent.mkdir(exist_ok=True)
            path.write_bytes(b"fixture")
        for name in run.PROGRAMS:
            path = base / (name + run.EXE)
            shutil.copyfile(sys.executable, path)
            path.chmod(0o700)
        return base / ("Pressure" + run.EXE)

    def test_missing_editor(self):
        folder = self.root / "missing"
        self.distribution(folder).unlink()
        self.rejected(folder, "expected one Pressure")

    def test_archive_escape(self):
        archive = self.root / "escape.zip"
        with zipfile.ZipFile(archive, "w") as z:
            z.writestr("../outside", "no")
        self.rejected(archive, "unsafe package path")

    def test_wrong_hash(self):
        folder = self.root / "complete"
        self.distribution(folder)
        bad = self.root / "corrupt.zip"
        with zipfile.ZipFile(bad, "w") as z:
            for member in folder.rglob("*"):
                if member.is_file():
                    z.write(member, member.relative_to(folder))
        self.rejected(bad, "SHA-256 mismatch", "--sha256", "0" * 64)

    def test_bad_binary(self):
        folder = self.root / "broken"
        self.distribution(folder).write_bytes(b"damaged")
        self.rejected(folder, "PE" if run.WIN else "bad Mach-O header" if run.MAC else "ELF")

    def test_mac_negative_fixture(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        with patch.multiple(run, MAC=True, WIN=False, EXE=""), patch.object(run, "mac_attributes", return_value=[]):
            folder = self.root / "broken"
            editor = self.distribution(folder)
            editor.write_bytes(b"damaged")
            suite = run.Suite(SimpleNamespace(package=folder, sha256=None), self.root)
            with self.assertRaisesRegex(run.Failure, "bad Mach-O header"):
                suite.package()

    def test_secret_in_copy(self):
        suite = run.Suite(None, self.root)
        suite.cli = Path(sys.executable)
        (suite.work / "leak.p1copy").write_bytes(b"x" * (2**20 - 8) + suite.key.encode("utf-16le"))
        with self.assertRaisesRegex(run.Failure, "canary exposed"):
            suite.secrets()

    def test_short_stem_fixture(self):
        source = self.root / "source.wav"
        with wave.open(str(source), "wb") as stream:
            stream.setparams((2, 2, 44100, 0, "NONE", ""))
            stream.writeframes(b"\\x01\\x10" * (2 * 44100 * 7))
        before = run.digest(source)
        clip = run.excerpt(source, 6)
        self.assertEqual(run.audio(clip)[0], (44100, 2, 2 * 44100 * 6))
        self.assertEqual(run.digest(source), before)
        with self.assertRaisesRegex(run.Failure, "shorter"):
            run.excerpt(source, 30)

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

    def test_linux_dynamic_libraries(self):
        from unittest.mock import patch
        def load(lib):
            if lib in {"libxkbcommon-x11.so.0", "libwayland-egl.so.1"}:
                raise OSError("missing")
        with patch("ctypes.CDLL", side_effect=load), patch.multiple(run, WIN=False, MAC=False):
            suite = run.Suite(None, self.root)
            with patch.object(subprocess, "Popen") as launch:
                with self.assertRaises(run.Failure) as err:
                    suite.clean()
                launch.assert_not_called()
            self.assertIn("libxkbcommon-x11.so.0 (libxkbcommon-x11-0)", str(err.exception))
            self.assertIn("libwayland-egl.so.1 (libwayland-egl1)", str(err.exception))
        workflow = (Path(run.__file__).resolve().parents[2] / ".github/workflows/pressure-e2e.yml").read_text()
        for pkg in run.LINUX_LIBRARIES.values():
            self.assertIn(pkg, workflow.split())

    def test_editor_exit_diagnostics(self):
        log = self.root / "stderr"
        log.write_text("panicked at /home/private name/src/x11.rs\n"
                       "Library libxkbcommon-x11.so could not be loaded.\n"
                       "C:\\Users\\private\\secret.txt\napi_key=other-value\nCANARY", encoding="utf8")
        result = run.editor_error(log, 101, "CANARY")
        self.assertIn("exit 101", result)
        self.assertIn("libxkbcommon-x11.so", result)
        for private in ("private", "other-value", "CANARY", "Users", "home"):
            self.assertNotIn(private, result)

    def test_windows_stream_and_reserved_names(self):
        sample = self.root / "sample.onnx"
        sample.write_bytes(b"fixture")
        self.assertFalse(run.marked_download(sample))
        Path(str(sample) + ":Zone.Identifier").write_bytes(b"marked")
        self.assertTrue(run.marked_download(sample))
        self.assertFalse(run.reserved_name("licensed"))
        self.assertTrue(run.reserved_name("NUL.wav"))
        self.assertTrue(run.reserved_name("com1"))

    def test_macos_editor_detection(self):
        from unittest.mock import patch, Mock
        # Simulate the paths a case-insensitive volume can return, including
        # an exact-name directory and a different-case regular file.
        root = Mock()
        noise = self.root / "notices" / "pressure"
        noise.mkdir(parents=True)
        directory = self.root / "licenses" / "Pressure"
        directory.mkdir(parents=True)
        wrong = self.root / "elsewhere" / "pressure"
        wrong.parent.mkdir()
        wrong.touch()
        editor = self.root / "Pressure"
        editor.touch()
        root.rglob.return_value = [noise, directory, wrong, editor]
        with patch.object(run, "EXE", ""):
            self.assertEqual(run.editors_in(root), [editor])
            root.rglob.assert_called_once_with("*")

    def test_macos_developer_tools(self):
        from unittest.mock import patch
        import os
        developer = "/Library/Developer/CommandLineTools"
        with patch.multiple(run, WIN=False, MAC=True), patch.dict(os.environ, DEVELOPER_DIR=developer):
            env = run.Suite(None, self.root).env
        self.assertEqual(env["DEVELOPER_DIR"], developer)
        denied = subprocess.CalledProcessError(69, "lipo", stderr=b"You have not agreed to the Xcode license")
        with patch.object(subprocess, "check_output", side_effect=[denied, b"arm64"]) as invoke:
            self.assertEqual(run.apple_tool("lipo", "-archs", "app", env=env), "arm64")
            self.assertEqual(invoke.call_args.args[0][0], developer + "/usr/bin/lipo")
            self.assertEqual(invoke.call_args.kwargs["env"]["DEVELOPER_DIR"], developer)
        with patch.object(subprocess, "check_output", side_effect=[denied, FileNotFoundError()]):
            with self.assertRaisesRegex(run.Skip, "Command Line Tools"):
                run.apple_tool("otool", "-L", "app", env=env)
        malformed = subprocess.CalledProcessError(1, "lipo", stderr=b"invalid file format")
        with patch.object(subprocess, "check_output", side_effect=malformed):
            with self.assertRaises(subprocess.CalledProcessError):
                run.apple_tool("lipo", "-archs", "app", env=env)

    def test_macos_distribution(self):
        from unittest.mock import patch, Mock
        from types import SimpleNamespace
        import ctypes
        # Model a universal Mach-O with a dependency in the system's shared cache.
        package = self.root / "Pressure One.app" / "Contents"
        binary = package / "MacOS"
        resources = package / "Resources"
        binary.mkdir(parents=True)
        resources.mkdir()
        for name in run.PROGRAMS:
            path = binary / name
            path.write_bytes(bytes.fromhex("cafebabe") + b"Mach-O fixture")
            path.chmod(0o700)
        for name in ("LICENSE", "NOTICE", "notices", "faust"):
            (resources / name).write_bytes(b"fixture")
        suite = run.Suite(SimpleNamespace(package=package.parent, sha256=None, disposable_vm=True), self.root)
        attrs = []
        def stub(argv, **kwargs):
            if argv[0] == "/usr/bin/xattr":
                attrs.append(argv[1])
                return b"com.apple.FinderInfo\n"
            if argv[0] == "/usr/bin/lipo":
                return b"x86_64 arm64\n"
            self.assertEqual(argv[:4], ["/usr/bin/otool", "-arch", "arm64", "-L"])
            return b"Pressure:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0)\n"
        cache = Mock(return_value=True)
        lib = SimpleNamespace(_dyld_shared_cache_contains_path=cache)
        with patch.multiple(run, MAC=True, WIN=False, EXE=""), patch.object(run.platform, "machine", return_value="arm64"), \
                patch.object(ctypes, "CDLL", return_value=lib), patch.object(subprocess, "check_output", side_effect=stub), \
                patch.object(suite, "run", return_value=SimpleNamespace(stdout=b"suhina-cli 0.0.1\n")) as invoke:
            suite.package()
            self.assertEqual(cache.call_count, len(run.PROGRAMS))
            self.assertIn(str(binary / "Pressure"), attrs)
            cache.return_value = False
            with self.assertRaisesRegex(run.Failure, "unresolved dylib"):
                run.check_binary(binary / "Pressure", suite.env)
            invoke.return_value.stdout = b"1\n"
            with patch.object(subprocess, "Popen") as launch:
                proc = launch.return_value
                proc.pid = 123
                proc.poll.side_effect = [None, 0]
                proc.wait.return_value = 0
                suite.clean()
                self.assertIn("unix id is 123", invoke.call_args.args[-1])
                self.assertIn("AXCloseButton", invoke.call_args.args[-1])
                proc.kill.assert_not_called()
        with patch.multiple(run, MAC=True, WIN=False), patch.object(subprocess, "check_output",
                                                                    return_value=b"com.apple.quarantine\n"):
            with self.assertRaisesRegex(run.Failure, "quarantined"):
                run.unpack(package, self.root / "blocked")

    def test_platform_tolerances(self):
        import struct
        def signal(filename, delta):
            p = self.root / filename
            data = struct.pack("<4f", .5, .5, .5, .5 + delta)
            p.write_bytes(struct.pack("<4sI4s4sIHHIIHH4sI", b"RIFF", 36 + len(data), b"WAVE", b"fmt ",
                                      16, 3, 2, 48000, 384000, 8, 32, b"data", len(data)) + data)
            return p
        limits = {"peak_abs_error_max": .0001, "rms_error_max": .00001}
        ref = signal("ref", 0)
        near = signal("near", .00001)
        run.compare_audio(near, ref, 2, limits, False, {})
        with self.assertRaisesRegex(run.Failure, "same-platform"):
            run.compare_audio(near, ref, 2, limits, True, {})
        with self.assertRaisesRegex(run.Failure, "tolerance"):
            run.compare_audio(signal("far", .00005), ref, 2, limits, False, {})
        with self.assertRaisesRegex(run.Failure, "frames"):
            run.compare_audio(ref, ref, 3, limits, True, {})

    def test_inference_progress(self):
        params = {"progressToken": "test", "progress": 0, "total": 14}
        event = {"method": "notifications/progress", "params": params}
        self.assertFalse(run.inference_progress(event, "test"))
        params["progress"] = 1
        self.assertFalse(run.inference_progress(event, "unrelated"))
        self.assertTrue(run.inference_progress(event, "test"))
        params["progress"] = 14
        self.assertFalse(run.inference_progress(event, "test"))

    def test_minimal_codex_config(self):
        path = self.root / "config.toml"
        path.write_text('# keep\n[mcp_servers.pressure]\ncommand = "worker"\nargs = ["sources"]\n', encoding="utf8")
        self.assertEqual(run.fake_codex_servers(path)["pressure"], {"command": "worker", "args": ["sources"]})


if __name__ == "__main__":
    unittest.main()

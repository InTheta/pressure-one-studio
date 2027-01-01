# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run the install scripts against made-up releases on a local server, in a temporary home.

On Windows this tests install.ps1 with Windows PowerShell and, when present, PowerShell 7. On Linux
and macOS it tests install.sh. The made-up Mac app is compiled with cc, signed ad hoc and packed with
ditto. It is marked as downloaded like a real one, so no test starts the installed copy: a stand-in
from outside the app plays the running editor. Works with Python 3.9.
"""
import functools
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import unittest
from zipfile import ZipFile

SITE = Path(__file__).resolve().parent
SKILL = SITE.parent / "skills/pressure-one-setup"
WINDOWS = os.name == "nt"
MAC = sys.platform == "darwin"
ASSET = ("Pressure-One-Windows-x64.zip" if WINDOWS else "Pressure-One-macOS-universal.zip" if MAC
         else "Pressure-One-Linux-x86_64.tar.gz")
TOP = "Pressure One" if WINDOWS else "Pressure One.app" if MAC else "Pressure-One-Linux-x86_64"
# Only versions with the setup command know this address. The scripts look for it.
KNOWS_SETUP = "https://mcp.openrouter.ai/mcp"
EXE = ".exe" if WINDOWS else ""
PROGRAMS = [n + EXE for n in ("Pressure", "pressure-runtime", "suhina-cli", "suhina-lua-runner", "suhina-plugin-host")]
CSC = Path(os.environ.get("SystemRoot", "C:/Windows")) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
# One program plays all five. With "wait" it stays open, as the editor does.
STUB = """using System; class P { static int Main(string[] a) {
 if (a.Length > 0 && a[0] == "wait") { System.Threading.Thread.Sleep(120000); return 0; }
 if (a.Length > 1 && a[0] == "setup") {
  if (a[1] == "undo") {
   string code = Environment.GetEnvironmentVariable("FAKE_UNDO") ?? "0";
   System.IO.File.WriteAllText(Environment.GetEnvironmentVariable("HOME") + "/undo-ran", string.Join(" ", a));
   Console.WriteLine(Environment.GetEnvironmentVariable("FAKE_ANSWER")); return int.Parse(code); }
  Console.WriteLine("fake setup check"); return 2; }
 return 0; }
}"""
# The same for macOS. The mark makes each version's programs differ.
STUB_C = r"""#include <stdio.h>
#include <string.h>
#include <unistd.h>
const char mark[] = MARK;
int main(int n, char **a) {
  if (n > 1 && !strcmp(a[1], "wait")) sleep(120);
  if (n > 2 && !strcmp(a[1], "setup")) { puts("fake setup check"); return 2; }
  return mark[0] == 0;
}
"""


def answer(**steps):
    """What setup undo --json prints, for ids given by state."""
    made = [{"action": {"kind": "none", "value": ""}, "detail": 'A "quoted" {detail}', "id": name, "state": state, "title": name}
            for state, name in steps.items()]
    return json.dumps({"ok": False, "platform": "test", "schema": 1, "steps": made, "version": "0"}, separators=(",", ":"))


SKILL_FILES = ("SKILL.md", "references/troubleshooting.md", "agents/openai.yaml", "scripts/setup_mcp.py")


def digest_of(path):
    """The SHA-256 of a file as GitHub serves it, whatever line endings the checkout has."""
    return hashlib.sha256(path.read_bytes().replace(b"\r\n", b"\n")).hexdigest()


def temporary(test, **options):
    """TemporaryDirectory(ignore_cleanup_errors=True), which Python 3.9 does not have."""
    folder = tempfile.mkdtemp(**options)
    test.addCleanup(shutil.rmtree, folder, ignore_errors=True)
    return Path(folder).resolve()


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if (Path(self.directory) / "cut").exists() and self.path.endswith(ASSET):
            # Promise the whole file, send half and hang up.
            data = Path(self.translate_path(self.path)).read_bytes()
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data[: len(data) // 2])
            self.close_connection = True
            return
        super().do_GET()


@unittest.skipUnless(WINDOWS and CSC.is_file() or MAC and shutil.which("cc") or sys.platform == "linux",
                     "needs Windows, Linux or macOS with the command line tools")
class Install(unittest.TestCase):
    shell = "powershell.exe"

    @classmethod
    def setUpClass(cls):
        cls.shared = Path(tempfile.mkdtemp())
        cls.addClassCleanup(shutil.rmtree, cls.shared, ignore_errors=True)
        cls.stubs = {}
        if WINDOWS:
            (cls.shared / "stub.cs").write_text(STUB)
            subprocess.run([CSC, "-nologo", f"-out:{cls.shared / 'stub.exe'}", cls.shared / "stub.cs"], check=True)
            cls.stub = (cls.shared / "stub.exe").read_bytes()

    def setUp(self):
        self.root = temporary(self, prefix="p1 test ")
        self.feed = self.root / "feed"
        self.feed.mkdir()
        self.home = self.root / "a home"
        self.home.mkdir()
        self.releases = []
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=str(self.feed)))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.url = f"http://127.0.0.1:{server.server_port}"
        if WINDOWS:
            self.place = self.home / "Local App/Programs/Pressure One"
            self.entry = self.home / "Roaming App/Microsoft/Windows/Start Menu/Programs/Pressure One.lnk"
        elif MAC:
            self.place = self.home / "Library/Application Support/Pressure One Installer"
            self.entry = None
        else:
            self.place = self.home / "data dir/pressure-one"
            self.entry = self.home / "data dir/applications/pressure-one.desktop"
        self.app = self.home / "Applications/Pressure One.app" if MAC else self.place / "app"
        self.bin = self.app / "Contents/MacOS" if MAC else self.app
        self.files = self.app / "Contents/Resources" if MAC else self.app
        # Where install.sh keeps its own things.
        self.state = self.place if MAC or WINDOWS else self.place / ".pressure-one-installer"

    # Made-up releases

    def mac_stub(self, mark):
        """A small program, compiled once for each version."""
        if mark not in self.stubs:
            source, target = self.shared / "stub.c", self.shared / ("stub " + mark.replace("/", "_"))
            source.write_text(STUB_C)
            subprocess.run(["cc", "-DMARK=" + json.dumps(mark), "-o", target, source], check=True)
            self.stubs[mark] = target
        return self.stubs[mark]

    def mac_archive(self, version, extra, skip, resource_count):
        folder = temporary(self) / TOP
        programs, resources = folder / "Contents/MacOS", folder / "Contents/Resources"
        programs.mkdir(parents=True)
        (resources / "faust").mkdir(parents=True)
        # Valid uninstall fixtures must be part of the signed bundle. Keep malformed
        # ZIP entries separate so they never become filesystem paths while packing.
        for n in range(resource_count):
            subfolder = resources / f"p{n:03}"
            subfolder.mkdir()
            (subfolder / "keep.txt").write_bytes(b"ours")
        (resources / "README.md").write_text(version)
        (resources / "faust/all lib.txt").write_text("lib")
        (folder / "Contents/Info.plist").write_bytes(plistlib.dumps({
            "CFBundleExecutable": "Pressure", "CFBundleIdentifier": "test.pressure-one.installer",
            "CFBundleName": "Pressure One", "CFBundlePackageType": "APPL"}))
        for name in PROGRAMS:
            if name not in skip:
                shutil.copy(self.mac_stub(self.mark(version)), programs / name)
                if name != "Pressure":
                    subprocess.run(["codesign", "--force", "--sign", "-", programs / name], check=True, capture_output=True)
        subprocess.run(["codesign", "--force", "--sign", "-", folder], check=True, capture_output=True)
        packed = folder.parent / "app.zip"
        subprocess.run(["ditto", "-c", "-k", "--keepParent", folder, packed], check=True)
        if extra:
            with ZipFile(packed, "a") as pack:
                for name, data in dict(extra).items():
                    pack.writestr(name, data)
        return packed.read_bytes()

    def mark(self, version):
        return version if version in ("0.1.0-beta.3", "0.1.0-beta.4") else version + " " + KNOWS_SETUP

    def program(self, name, version):
        mark = self.mark(version)
        if WINDOWS:
            return self.stub + f"{name} {mark}".encode()
        if name == "Pressure" and mark != "script":
            return Path("/bin/sleep").read_bytes() + mark.encode()
        text = ("""if [ "$2" = undo ]; then echo "$*" >"$HOME/undo-ran"; printf '%s\\n' "$FAKE_ANSWER"; """
                """exit "${FAKE_UNDO:-0}"; fi\n"""
                'if [ "$1" = setup ]; then echo "fake setup check"; exit 2; fi')
        return f"#!/bin/sh\n# {name} {mark}\n{text}\n".encode()

    def archive(self, version, extra=(), skip=(), resource_count=0):
        if MAC:
            return self.mac_archive(version, extra, skip, resource_count)
        members = {f"{TOP}/{n}": self.program(n, version) for n in PROGRAMS if n not in skip}
        members |= {f"{TOP}/README.md": version.encode(), f"{TOP}/faust/all lib.txt": b"lib",
                    f"{TOP}/pressure-one.png": b"png"} | dict(extra)
        members.update({f"{TOP}/p{n:03}/keep.txt": b"ours" for n in range(resource_count)})
        out = io.BytesIO()
        if WINDOWS:
            with ZipFile(out, "w") as pack:
                for name, data in members.items():
                    pack.writestr(name, data)
        else:
            with tarfile.open(fileobj=out, mode="w:gz") as pack:
                for name, data in members.items():
                    info = tarfile.TarInfo(name)
                    info.size = len(data)
                    info.mode = 0o755 if Path(name).name in PROGRAMS else 0o644
                    pack.addfile(info, io.BytesIO(data))
        return out.getvalue()

    def publish(self, version, sums=True, listed=True, **archive):
        folder = self.feed / "download" / f"pressure-one-v{version}"
        folder.mkdir(parents=True)
        data = self.archive(version, **archive)
        (folder / ASSET).write_bytes(data)
        names = [ASSET]
        if sums:
            (folder / "SHA256SUMS").write_text(f"{'0' * 64}  other.zip\n{hashlib.sha256(data).hexdigest()}  {ASSET}\n")
            names.append("SHA256SUMS")
        if listed:
            base = f"{self.url}/download/pressure-one-v{version}/"
            # A link in the notes must not count as an asset.
            notes = json.dumps({"browser_download_url": f"{self.url}/download/pressure-one-v9.9.9/{ASSET}"})
            self.releases.append({"tag_name": f"pressure-one-v{version}", "draft": False, "prerelease": "-" in version,
                                  "body": notes, "assets": [{"name": n, "size": (folder / n).stat().st_size,
                                                             "browser_download_url": base + n} for n in names]})
        (self.feed / "releases.json").write_text(json.dumps(self.releases, indent=2))
        return folder

    def serve_skill(self):
        for name in SKILL_FILES:
            path = self.feed / "skill" / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes((SKILL / name).read_bytes().replace(b"\r\n", b"\n"))

    # Running the script

    def environment(self):
        env = {k: v for k, v in os.environ.items() if k.upper() not in
               ("PSMODULEPATH", "SUDO_USER", "DISPLAY", "WAYLAND_DISPLAY", "CLAUDE_CONFIG_DIR", "CODEX_HOME")}
        env.update(HOME=str(self.home), PRESSURE_ONE_TEST_FEED=self.url, FAKE_ANSWER=answer(ready="codex.pressure"))
        if WINDOWS:
            env.update(USERPROFILE=str(self.home), LOCALAPPDATA=str(self.home / "Local App"),
                       APPDATA=str(self.home / "Roaming App"))
        else:
            env.update(XDG_DATA_HOME=str(self.home / "data dir"))
        return env

    def run_script(self, *args, code=0, patch=None, **env):
        """Options are written the Linux way: --dry-run becomes -DryRun."""
        text = (SITE / ("install.ps1" if WINDOWS else "install.sh")).read_text(encoding="utf8")
        if WINDOWS:
            # An editor someone has open on this computer is not part of the test.
            line = "$paths += @(Get-Process -Name Pressure -ErrorAction SilentlyContinue | ForEach-Object { $_.Path })"
            patch = [*(patch or ()), (line, "")]
        for old, new in patch or ():
            self.assertIn(old, text)
            text = text.replace(old, new)
        script = self.root / "script.txt"
        script.write_bytes(text.encode("utf8"))
        if WINDOWS:
            words = []
            for arg in args:
                if str(arg).startswith("--"):
                    words.append("-" + {"dir": "InstallDir"}.get(arg[2:], "".join(w.title() for w in arg[2:].split("-"))))
                else:
                    words.append("'" + str(arg).replace("'", "''") + "'")
            # The documented route: no script file runs, so no execution policy is involved or changed.
            command = (f"try {{ & ([scriptblock]::Create([IO.File]::ReadAllText('{script}'))) {' '.join(words)} }} "
                       "catch { Write-Verbose stopped }; exit $LASTEXITCODE")
            call = [self.shell, "-NoProfile", "-NonInteractive", "-Command", command]
        else:
            call = [self.shell if self.shell != "powershell.exe" else "sh", script, *map(str, args)]
        done = subprocess.run(call, env=self.environment() | env, cwd=self.root, capture_output=True, text=True,
                              encoding="utf8", errors="replace", timeout=180)
        output = done.stdout + done.stderr
        # A missing audio library on the test computer is the script's business, not the test's.
        expected = (0, 2) if code == 0 and "sudo apt install" in output else (code,) if code is not None else (0, 1)
        self.assertIn(done.returncode, expected, output)
        return output

    def snapshot(self, folder=None):
        folder = folder or self.home
        return {str(p.relative_to(folder)): (hashlib.sha256(p.read_bytes()).hexdigest(), p.stat().st_mtime_ns)
                for p in sorted(folder.rglob("*"))
                # PowerShell keeps its own start-up cache in AppData.
                if p.is_file() and p.relative_to(folder).parts[0] != "AppData"}

    def installed(self):
        return (self.files / "README.md").read_text()

    def start(self, program):
        args = ["wait"] if WINDOWS else ["120"]
        # On a Mac the stand-in runs from outside the app under the installed program's name.
        process = subprocess.Popen([str(program), *(["wait"] if MAC else args)], stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL, executable=str(self.mac_stub("editor")) if MAC else None)

        def stop():
            process.kill()
            process.wait()
        self.addCleanup(stop)
        return process

    # Tests

    def test_newest_release_installs_once_and_again_changes_nothing(self):
        for version in ("0.1.0-beta.9", "0.1.0-beta.10", "0.1.0-beta.2"):
            self.publish(version)
        self.publish("0.1.0-beta.11", sums=False)
        before = self.snapshot()
        self.assertIn("0.1.0-beta.10", self.run_script("--dry-run"))
        self.assertEqual(before, self.snapshot())
        self.assertFalse(self.place.exists())
        output = self.run_script()
        self.assertEqual(self.installed(), "0.1.0-beta.10")
        self.assertTrue((self.files / "faust/all lib.txt").is_file())
        if self.entry:
            self.assertTrue(self.entry.is_file())
        if MAC:
            self.assertNotIn("fake setup check", output)
            self.assertIn("setup check", output)
        elif "sudo apt install" not in output:
            self.assertIn("fake setup check", output)
        self.assertFalse((self.place / "staging").exists())
        before = self.snapshot()
        self.assertIn("Nothing changed", self.run_script())
        self.assertEqual(before, self.snapshot())

    def test_a_finished_release_comes_first_and_is_not_a_downgrade(self):
        self.publish("0.2.0-beta.1")
        self.run_script()
        self.publish("0.1.0")
        self.assertIn("newer than 0.1.0", self.run_script())
        self.assertEqual(self.installed(), "0.2.0-beta.1")
        self.run_script("--uninstall")
        self.assertIn("0.1.0 ", self.run_script("--dry-run"))

    def test_update_rollback_and_uninstall_keep_other_files(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.publish("0.1.0-beta.6")
        project = self.home / "Documents/song.p1proj"
        project.parent.mkdir()
        project.write_text("song")
        self.run_script("--version", "0.1.0-beta.4")
        mine = self.app / "mine.p1proj"
        # Nobody saves into a Mac app, and a file there would break its signature.
        if not MAC:
            mine.write_text("mine")
        self.run_script("--version", "pressure-one-v0.1.0-beta.5")
        self.assertEqual(self.installed(), "0.1.0-beta.5")
        self.assertIn("beta.4 is back", self.run_script("--rollback"))
        self.assertEqual(self.installed(), "0.1.0-beta.4")
        self.run_script("--rollback")
        self.assertEqual(self.installed(), "0.1.0-beta.5")
        self.run_script()
        self.assertEqual(self.installed(), "0.1.0-beta.6")
        kept = [p for p in self.state.iterdir() if p.is_dir() and p.name not in ("app", "current")]
        self.assertEqual(len(kept), 1, kept)
        if not MAC:
            self.assertEqual(mine.read_text(), "mine")
        before = self.snapshot()
        self.run_script("--uninstall", "--dry-run")
        self.assertEqual(before, self.snapshot())
        self.run_script("--uninstall")
        self.assertEqual(project.read_text(), "song")
        if not MAC:
            self.assertEqual(mine.read_text(), "mine")
            self.assertEqual([p.name for p in self.app.iterdir()], ["mine.p1proj"])
            self.assertFalse(self.entry.exists())
            self.run_script()
            self.assertEqual(self.installed(), "0.1.0-beta.6")
            mine.unlink()
            self.run_script("--uninstall")
        self.assertFalse(self.place.exists())
        self.assertFalse(self.app.exists())

    def test_old_versions_are_not_told_to_run_the_setup_check(self):
        self.publish("0.1.0-beta.4")
        output = self.run_script()
        self.assertNotIn("setup check with", output)
        self.assertNotIn("fake setup check", output)
        if "sudo apt install" not in output:
            self.assertIn("no setup check", output)

    @unittest.skipUnless(sys.platform == "linux", "only Linux needs system libraries")
    def test_missing_libraries_are_the_last_thing_said(self):
        folder = self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        patch = [("known=$(PATH=\"$PATH:/sbin:/usr/sbin\" ldconfig -p 2>/dev/null)", "known=none")]
        archive = ("--archive", folder / ASSET, "--version", "0.1.0-beta.4")
        # Also when the same version is there already, a newer one is, or the earlier one comes back.
        for args in (archive, archive, (*archive, "--quiet"), (), (), ("--quiet",), ("--version", "0.1.0-beta.5"), ("--rollback",)):
            lines = self.run_script(*args, patch=patch, code=2).rstrip().splitlines()
            self.assertRegex(lines[-1], r"^  sudo apt install libasound2t64 .*libxkbcommon-x11-0 \S.*\S$")
            self.assertIn("ONE MORE STEP", "\n".join(lines[-6:]))
        self.run_script("--version", "0.1.0-beta.5", patch=patch, code=2)
        self.releases = [r for r in self.releases if r["tag_name"].endswith("beta.4")]
        (self.feed / "releases.json").write_text(json.dumps(self.releases))
        output = self.run_script(patch=patch, code=2)
        self.assertIn("newer than 0.1.0-beta.4", output)
        self.assertIn("sudo apt install", output)
        # With nothing missing, the same runs end well. This computer may lack some itself.
        everything = [("known=$(PATH=\"$PATH:/sbin:/usr/sbin\" ldconfig -p 2>/dev/null)", "known=''")]
        self.assertNotIn("ONE MORE STEP", self.run_script(*archive[:2], "--version", "0.1.0-beta.5", patch=everything))

    # Removing agent connections

    def removed(self, *args, code=0, **env):
        """Install, uninstall and say whether setup undo ran."""
        ran = self.home / "undo-ran"
        if ran.exists():
            ran.unlink()
        self.run_script()
        output = self.run_script("--uninstall", *args, code=code, **env)
        self.assertEqual(self.app.exists(), code != 0, output)
        return output, ran.read_text().strip() if ran.exists() else None

    @unittest.skipIf(MAC, "the made-up app cannot be approved, so it may not run")
    def test_uninstall_removes_agent_connections_first(self):
        self.publish("0.1.0-beta.5")
        output, ran = self.removed()
        self.assertEqual(ran, "setup undo --json")
        self.assertIn("Removed the agent connections", output)
        self.assertNotIn("mcp remove", output)
        output, ran = self.removed(FAKE_UNDO="2", FAKE_ANSWER=answer(changed="claude.pressure", skipped="codex.suno"))
        self.assertRegex(output, r"they were left: claude\.pressure\s")
        output, ran = self.removed("--agents", "keep")
        self.assertIsNone(ran)
        self.assertIn("claude mcp remove", output)

    @unittest.skipIf(MAC, "the made-up app cannot be approved, so it may not run")
    def test_uninstall_stops_when_a_connection_is_still_there(self):
        self.publish("0.1.0-beta.5")
        good = answer(ready="codex.pressure")
        for name, code, text, shown in (
                ("ours is left", "1", answer(ready="codex.cli", failed="codex.pressure"), "codex.pressure"),
                ("ours and a changed one are left", "1", answer(changed="claude.pressure", failed="codex.pressure"), "codex.pressure"),
                # What the engine said before: the client is gone and its entries were passed over.
                ("client is missing", "2", answer(missing="codex.cli", skipped="codex.pressure"), "codex.cli"),
                ("a state nobody knows", "0", answer(paused="codex.pressure"), "codex.pressure"),
                ("a state in capitals", "0", answer(Ready="codex.pressure"), "codex.pressure"),
                ("failed without a name", "1", good, "unknown"),
                ("something is left but not what", "2", good, "unknown"),
                ("no answer", "0", "", "Could not tell"),
                ("not JSON", "0", "Error: no", "Could not tell"),
                ("cut off", "0", good[:-3], "Could not tell"),
                ("another schema", "0", good.replace('"schema":1', '"schema":2'), "Could not tell"),
                ("no schema", "0", good.replace('"schema":1,', ""), "Could not tell"),
                ("no steps", "0", '{"ok":true,"schema":1}', "Could not tell"),
                ("a list cut short", "0", '{"schema":1,"steps":[}', "Could not tell"),
                ("a comma too many", "0", good.replace("}]", "},]"), "Could not tell"),
                ("a comment", "0", good.replace('"steps"', '/* x */"steps"'), "Could not tell"),
                ("single quotes", "0", good.replace('"', "'"), "Could not tell"),
                ("two answers", "0", good + good, "Could not tell"),
                ("words around it", "0", "done " + good, "Could not tell"),
                ("true for a schema", "0", good.replace('"schema":1', '"schema":true'), "Could not tell"),
                ("text for a schema", "0", good.replace('"schema":1', '"schema":"1"'), "Could not tell"),
                ("schema only inside a step", "0", good.replace('"schema":1,', "").replace('"action":', '"schema":1,"action":'), "Could not tell"),
                ("steps that are not a list", "0", '{"schema":1,"steps":{}}', "Could not tell"),
                ("a step without a state", "0", good.replace('"state":"ready"', '"title":"x"'), "Could not tell"),
                ("another exit code", "7", good, "Could not tell")):
            with self.subTest(name):
                output, ran = self.removed(code=1, FAKE_UNDO=code, FAKE_ANSWER=text)
                self.assertEqual(ran, "setup undo --json")
                self.assertIn(shown, output)
                self.assertIn("still installed", output)
                self.assertRegex(output, "--?[Aa]gents keep")
                self.assertEqual(self.installed(), "0.1.0-beta.5")

    def test_uninstall_prints_commands_when_setup_cannot_run(self):
        # On a Mac nobody has approved this app. Elsewhere, Beta 4 has no setup command.
        self.publish("0.1.0-beta.5" if MAC else "0.1.0-beta.4")
        output, ran = self.removed()
        self.assertIsNone(ran)
        self.assertIn("claude mcp remove", output)

    def test_uninstall_asks_first_when_another_copy_is_there(self):
        self.publish("0.1.0-beta.5")
        self.run_script()
        there = self.root / "second copy"
        self.run_script("--dir", there)
        app = there / (TOP if MAC else "app")
        before = self.snapshot(there)
        output = self.run_script("--uninstall", "--dir", there, code=2)
        self.assertIn("Another copy of Pressure One is at", output)
        self.assertEqual(before, self.snapshot(there))
        self.assertFalse((self.home / "undo-ran").exists())
        self.run_script("--uninstall", "--dir", there, "--agents", "remove")
        self.assertFalse(app.exists())
        self.assertEqual((self.home / "undo-ran").exists(), not MAC)
        self.assertEqual(self.installed(), "0.1.0-beta.5")

    def failing(self, message, *args, **options):
        before = self.snapshot()
        output = self.run_script(*args, code=options.pop("code", 1), **options)
        self.assertRegex(output, message)
        self.assertEqual(before, self.snapshot())
        self.assertEqual(self.installed(), "0.1.0-beta.4")

    def test_failures_leave_the_old_install_working(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        folder = self.publish("0.1.0-beta.5")
        good = (folder / ASSET).read_bytes()
        with self.subTest("cut short"):
            (self.feed / "cut").touch()
            self.failing("did not finish|does not match")
            (self.feed / "cut").unlink()
        with self.subTest("wrong hash"):
            (folder / ASSET).write_bytes(good[:-1] + bytes([good[-1] ^ 1]))
            self.failing("does not match its published SHA-256")
            (folder / ASSET).write_bytes(good)
        with self.subTest("no entry"):
            sums = (folder / "SHA256SUMS").read_text()
            (folder / "SHA256SUMS").write_text("0" * 64 + "  other.zip\n")
            self.failing("SHA256SUMS has no")
            (folder / "SHA256SUMS").write_text(sums)
        with self.subTest("no space"):
            patch = [("(New-Object System.IO.DriveInfo ([IO.Path]::GetPathRoot($Path))).AvailableFreeSpace", "[long]1000")
                     if WINDOWS else ("have=$(free_kb \"$root\")", "have=1")]
            self.failing("Not enough disk space", patch=patch)
        with self.subTest("no network"):
            self.failing("Could not reach GitHub", PRESSURE_ONE_TEST_FEED="http://127.0.0.1:9")
        with self.subTest("no such version"):
            self.failing("Could not find", "--version", "0.9.9")
        with self.subTest("swap fails"):
            patch = [("if (!(Test-Intact $Record)) { throw 'The installed", "if ($true) { throw 'The installed") if WINDOWS
                     else ('if ! mv "$1" "$app"; then', "if true; then")]
            self.failing("old one is back|unchanged", patch=patch)
        self.run_script()
        self.assertEqual(self.installed(), "0.1.0-beta.5")

    def sentinels(self, folder):
        """Someone's own files, under every name the installer has ever used."""
        for name in ("staging", "next", "aside", "current", "previous", "lock", "app", "staging/files", "aside/app"):
            (folder / name).mkdir(parents=True, exist_ok=True)
            (folder / name / "my song.p1proj").write_text("mine: " + name)
        for name in ("swap.json", "current.json", "previous.json", "install.lock", "version"):
            (folder / name).write_text("mine: " + name)

    def test_a_folder_with_other_files_is_never_touched(self):
        folder = self.publish("0.1.0-beta.4")
        broken = self.root / "broken"
        shutil.copytree(folder, broken)
        (broken / "SHA256SUMS").write_text(f"{'0' * 64}  {ASSET}\n")
        theirs = self.root / "my music"
        # On a Mac the app goes beside other things on purpose. Only the installer's own folder must be new.
        self.sentinels(theirs / ".pressure-one-installer" if MAC else theirs)
        before = self.snapshot(theirs)
        for args in (("--archive", broken / ASSET), ("--archive", folder / ASSET), (), ("--dry-run",), ("--rollback",)):
            with self.subTest(args):
                self.run_script("--dir", theirs, *args, code=1)
                self.assertEqual(before, self.snapshot(theirs))
        self.run_script("--dir", theirs, "--uninstall")
        self.assertEqual(before, self.snapshot(theirs))
        # One name alone is enough to stop.
        for name in ("staging", "next", "aside"):
            with self.subTest(name):
                one = self.root / ("only " + name)
                inside = one / ".pressure-one-installer" if MAC else one
                (inside / name).mkdir(parents=True)
                (inside / name / "song.p1proj").write_text("mine")
                before = self.snapshot(one)
                self.assertIn("did not install", self.run_script("--dir", one, "--archive", broken / ASSET, code=1))
                self.assertEqual(before, self.snapshot(one))

    def link(self, place, target):
        """A link that needs no special rights: a junction on Windows."""
        if WINDOWS:
            import _winapi
            _winapi.CreateJunction(str(target), str(place))
        else:
            os.symlink(target, place)

    def unlink(self, place):
        os.rmdir(place) if WINDOWS else os.unlink(place)

    def test_a_link_in_place_of_an_owned_folder_is_never_followed(self):
        for version in ("0.1.0-beta.4", "0.1.0-beta.5", "0.1.0-beta.6"):
            self.publish(version)
        self.run_script("--version", "0.1.0-beta.4")
        self.run_script("--version", "0.1.0-beta.5")
        kept = next(self.place.glob("rollback-studio-*")) if WINDOWS else self.state / "previous"
        places = {"app": self.app, "inside the app": self.files / "faust", "kept version": kept,
                  "the folder itself": self.place, "its parent": self.place.parent}
        if not WINDOWS:
            places.update({"kept app": kept / "app", "metadata": self.state / "current", "state": self.state})
        for name, place in places.items():
            # Someone's own folder that looks just like ours, which is the worst case, and the real one.
            theirs, real = self.root / ("theirs " + name), self.root / ("real " + name)
            shutil.copytree(place, theirs)
            (theirs / "README.md").write_text("mine")
            (theirs / "song.p1proj").write_text("mine")
            place.rename(real)
            self.link(place, theirs)
            before, before_real = self.snapshot(theirs), self.snapshot(real)
            for args in (("--uninstall",), ("--uninstall", "--agents", "keep"), ("--rollback",), ("--version", "0.1.0-beta.6"),
                         ("--uninstall", "--dry-run")):
                with self.subTest(name, args=args):
                    output = self.run_script(*args, code=1)
                    self.assertIn("Found a link", output)
                    self.assertIn("Nothing was changed", output)
                    self.assertEqual(before, self.snapshot(theirs))
                    self.assertEqual(before_real, self.snapshot(real))
            self.unlink(place)
            real.rename(place)
        # A link back to the real folder, moved elsewhere, is refused as well.
        moved = self.root / "moved"
        self.place.rename(moved)
        self.link(self.place, moved)
        before = self.snapshot(moved)
        self.assertIn("Found a link", self.run_script("--uninstall", code=1))
        self.assertEqual(before, self.snapshot(moved))
        self.unlink(self.place)
        moved.rename(self.place)
        self.run_script("--uninstall")
        self.assertFalse(self.place.exists())

    def test_a_folder_swapped_for_a_link_during_uninstall_is_not_followed(self):
        # Another program swaps a folder as soon as the first file is gone. Whoever wins, the file
        # behind the link must survive, so the result does not depend on who is faster.
        self.publish("0.1.0-beta.4", resource_count=120)
        self.run_script()
        theirs = self.root / "theirs"
        theirs.mkdir()
        (theirs / "keep.txt").write_text("mine")
        ready = self.root / "ready link"
        self.link(ready, theirs)
        done = threading.Event()

        def swap():
            while (self.files / "p000/keep.txt").exists() and not done.is_set():
                pass
            try:
                (self.files / "p119").rename(self.root / "moved")
                ready.rename(self.files / "p119")
            except OSError:
                pass  # It came too late, or Windows held the folder.
        other = threading.Thread(target=swap)
        other.start()
        self.run_script("--uninstall", "--agents", "keep", code=None)
        done.set()
        other.join()
        self.assertEqual((theirs / "keep.txt").read_text(), "mine")

    def test_links_planted_in_working_folders_are_not_followed(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.run_script("--version", "0.1.0-beta.4")
        theirs = self.root / "theirs"
        for name in ("app", "files"):
            (theirs / name).mkdir(parents=True)
            (theirs / name / "song.p1proj").write_text("mine")
        for name in ("version", "sha256", "files.txt", "programs", "pid", "README.md"):
            (theirs / name).write_text("mine")
        before = self.snapshot(theirs)
        for name in ("lock", "aside", "next", "try-" + "0" * 32, "staging", "kept-1"):
            self.link(self.state / name, theirs)
            for args in ((), ("--uninstall",)):
                with self.subTest(name, args=args):
                    self.assertIn("Found a link", self.run_script(*args, code=1))
                    self.assertEqual(before, self.snapshot(theirs))
            self.unlink(self.state / name)
        self.run_script()
        self.assertEqual(self.installed(), "0.1.0-beta.5")

    @unittest.skipIf(WINDOWS, "file links need special rights on Windows")
    def test_linked_records_are_not_followed(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.run_script("--version", "0.1.0-beta.4")
        self.run_script()
        for path in (self.state / "owner", self.state / "current/files", self.state / "previous/programs", self.bin / PROGRAMS[1]):
            real = self.root / "real file"
            path.rename(real)
            os.symlink(real, path)
            before = self.snapshot()
            for args in (("--uninstall",), ("--rollback",)):
                with self.subTest(path.name, args=args):
                    self.assertIn("Found a link", self.run_script(*args, code=1))
                    self.assertEqual(before, self.snapshot())
            path.unlink()
            real.rename(path)
        if self.entry:
            # The menu entry is a link into someone's own settings.
            mine = self.root / "mine.desktop"
            self.entry.rename(mine)
            os.symlink(mine, self.entry)
            text = mine.read_text()
            self.run_script("--uninstall")
            self.assertEqual(mine.read_text(), text)
            self.assertTrue(self.entry.is_symlink())

    def test_a_new_install_does_not_go_through_a_link(self):
        self.publish("0.1.0-beta.4")
        theirs = self.root / "theirs"
        theirs.mkdir()
        self.link(self.root / "chosen", theirs)
        if MAC:
            (self.root / "folder").mkdir()
            self.link(self.root / "folder" / TOP, theirs)
        self.assertIn("Found a link", self.run_script("--dir", self.root / ("folder" if MAC else "chosen"), code=1))
        self.assertEqual(list(theirs.iterdir()), [])
        # A parent that was a link all along is someone's own layout and keeps working.
        deep = self.root / "chosen/Pressure One here"
        self.run_script("--dir", deep)
        self.assertTrue((theirs / "Pressure One here").is_dir())
        self.run_script("--dir", deep, "--uninstall")
        self.assertFalse((theirs / "Pressure One here" / ("Pressure One.app" if MAC else "app")).exists())

    def test_an_edited_skill_with_links_is_left_alone(self):
        self.serve_skill()
        self.run_script("--skill", "claude")
        skill = self.home / ".claude/skills/pressure-one-setup"
        theirs = self.root / "theirs"
        (skill / "references").rename(theirs)
        self.link(skill / "references", theirs)
        before = self.snapshot(theirs)
        self.assertIn("was changed", self.run_script("--skill", "claude", code=2))
        self.assertEqual(before, self.snapshot(theirs))

    def marker(self, folder, *lines):
        """Write the installer's mark the way a person or another program might."""
        state = folder if WINDOWS or MAC else folder / ".pressure-one-installer"
        state.mkdir(parents=True, exist_ok=True)
        (folder / ".pressure-one-installer" if WINDOWS else state / "owner").write_text("\n".join(lines) + "\n")
        return state

    def test_a_mark_alone_proves_nothing(self):
        folder = self.publish("0.1.0-beta.4")
        broken = self.root / "broken"
        shutil.copytree(folder, broken)
        (broken / "SHA256SUMS").write_text(f"{'0' * 64}  {ASSET}\n")
        whole = ["Pressure One installer 2", "id " + "a" * 32]
        for name, lines in {"old": ["Pressure One installer 1"], "line": whole[:1], "whole": whole}.items():
            for extra in ("install.lock", "lock", "lock-1", "current", "next", "aside", "previous", "staging", "current.json"):
                theirs = self.root / f"{name} {extra}"
                # On a Mac the installer's own folder lies inside the chosen one.
                place = theirs / ".pressure-one-installer" if MAC else theirs
                state = self.marker(place, *lines, f"path {place if WINDOWS or MAC else place / '.pressure-one-installer'}",
                                    f"app {theirs / TOP if MAC else theirs / 'app'}")
                if "." in extra:
                    (state / extra).write_text("mine")
                else:
                    (state / extra).mkdir()
                    (state / extra / "song.p1proj").write_text("mine")
                before = self.snapshot(theirs)
                for args in (("--archive", broken / ASSET), ("--rollback",), ("--uninstall",)):
                    with self.subTest(name, extra=extra, args=args[0]):
                        code = 0 if args == ("--uninstall",) and name == "old" else 1
                        self.run_script("--dir", theirs, *args, code=code)
                        self.assertEqual(before, self.snapshot(theirs))

    def test_someone_elses_lock_is_left_alone(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.run_script("--version", "0.1.0-beta.4")
        if WINDOWS:
            (self.place / "install.lock").write_text("mine")
            self.failing("there is a file of that name already", code=2)
            self.assertEqual((self.place / "install.lock").read_text(), "mine")
            return
        for name in ("lock", "lock-1"):
            (self.state / name).mkdir()
            (self.state / name / "pid").write_text("mine")
        self.run_script()
        for name in ("lock", "lock-1"):
            self.assertEqual((self.state / name / "pid").read_text(), "mine")

    def test_records_cannot_reach_outside_the_app(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.run_script("--version", "0.1.0-beta.4")
        self.run_script()
        victim = self.root / "victim.txt"
        victim.write_text("mine")
        up = os.path.relpath(victim, self.app).replace(os.sep, "/")
        for which in ("current", "previous"):
            record = self.place / f"{which}.json" if WINDOWS else self.state / which / "files"
            good = record.read_bytes()
            for name in (up, "faust/../" + up, str(victim).replace(os.sep, "/"), "..", ""):
                if WINDOWS:
                    data = json.loads(good)
                    data["files"].append(name)
                    record.write_text(json.dumps(data))
                else:
                    record.write_bytes(good + name.encode() + b"\n")
                for args in (("--uninstall",), ("--rollback",), ()):
                    with self.subTest(which, name=name, args=args):
                        before = self.snapshot()
                        self.assertIn("do not fit together", self.run_script(*args, code=1))
                        self.assertEqual(before, self.snapshot())
                        self.assertEqual(victim.read_text(), "mine")
            record.write_bytes(good)
        self.assertIn("beta.4 is back", self.run_script("--rollback"))

    @unittest.skipUnless(WINDOWS, "install.sh keeps no journal")
    def test_a_journal_cannot_reach_outside_the_folder(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        theirs = self.root / "theirs"
        theirs.mkdir()
        (theirs / "song.p1proj").write_text("mine")
        current = json.loads((self.place / "current.json").read_text(encoding="utf8"))
        good = {"backup": "rollback-studio-" + "b" * 32, "from": str(self.place / ("rollback-studio-" + "c" * 32)), "old": [], "new": [],
                "receipt": ".clients-" + "b" * 32, "current": current, "previous": None}
        for change in ({"from": str(theirs)}, {"new": ["../../../song.p1proj"]}, {"old": ["..\\x"]}, {"backup": "..\\theirs"},
                       {"receipt": "..\\song.p1proj"}, {"current": {"version": "x"}}):
            with self.subTest(change):
                (self.place / "swap.json").write_text(json.dumps(good | change))
                before = self.snapshot()
                self.assertIn("do not fit together", self.run_script(code=1))
                self.assertEqual(before, self.snapshot())
                self.assertEqual((theirs / "song.p1proj").read_text(), "mine")

    def test_a_first_install_that_was_cut_off_can_be_repeated(self):
        self.publish("0.1.0-beta.4")
        stop = "        Assert-Place\n        Invoke-Swap $unpacked" if WINDOWS else '    mkdir -p "$(dirname "$app")" && swap "$staged"'
        kill = "[Diagnostics.Process]::GetCurrentProcess().Kill(); " if WINDOWS else "kill -9 $$; "
        self.run_script(patch=[(stop, kill + stop)], code=4294967295 if WINDOWS else -9)
        self.assertFalse(self.app.exists())
        self.assertIn("You can delete it", self.run_script())
        self.assertEqual(self.installed(), "0.1.0-beta.4")

    def test_files_put_beside_an_install_survive(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        mine = []
        for name in ("staging", "next", "aside", "try-mine"):
            if MAC and name in ("next", "aside"):
                continue  # There the installer's folder holds nothing of anyone else's.
            (self.place / name).mkdir()
            mine.append(self.place / name / "song.p1proj")
            mine[-1].write_text("mine")
        folder = self.publish("0.1.0-beta.5")
        good = (folder / ASSET).read_bytes()
        (folder / ASSET).write_bytes(good + b"x")
        self.run_script(code=1)
        (folder / ASSET).write_bytes(good)
        self.run_script()
        self.run_script("--rollback")
        self.run_script("--uninstall")
        self.assertEqual([p.read_text() for p in mine], ["mine"] * len(mine))

    def test_an_empty_folder_of_theirs_is_kept(self):
        self.publish("0.1.0-beta.4")
        theirs = self.root / "empty"
        theirs.mkdir()
        self.run_script("--dir", theirs)
        self.run_script("--dir", theirs, "--uninstall")
        self.assertEqual(list(theirs.iterdir()), [])

    def test_a_damaged_earlier_version_is_not_put_back(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.run_script("--version", "0.1.0-beta.4")
        self.run_script()
        kept = next(self.place.glob("rollback-studio-*")) if WINDOWS else self.state / "previous/app"
        programs = kept / "Contents/MacOS" if MAC else kept
        record = self.place / "previous.json" if WINDOWS else self.state / "previous/programs"

        def refused():
            before = self.snapshot()
            self.assertRegex(self.run_script("--rollback", code=1), "damaged or incomplete|do not fit together")
            self.assertEqual(before, self.snapshot())
            self.assertEqual(self.installed(), "0.1.0-beta.5")
        for name in PROGRAMS:
            with self.subTest("missing", name=name):
                (programs / name).rename(self.root / name)
                refused()
                shutil.move(str(self.root / name), str(programs / name))
        with self.subTest("changed"):
            good = (programs / PROGRAMS[2]).read_bytes()
            (programs / PROGRAMS[2]).write_bytes(good + b"x")
            refused()
            (programs / PROGRAMS[2]).write_bytes(good)
        good = record.read_bytes()
        if WINDOWS:
            short = json.loads(good)
            del short["programs"][PROGRAMS[1]]
            bad = [json.dumps(short).encode()]
        else:
            lines = good.splitlines(True)
            bad = [b"", b"".join(lines[:-1]), b"".join(lines[:-1]) + lines[0], good + lines[0]]
        for text in bad:
            with self.subTest("record", text=text[-60:]):
                record.write_bytes(text)
                refused()
        record.write_bytes(good)
        self.assertIn("beta.4 is back", self.run_script("--rollback"))

    @unittest.skipIf(WINDOWS, "install.ps1 undoes a failed swap at once")
    def test_a_failure_late_in_the_swap_loses_nothing(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        for stop in ('mv "$state/next" "$state/current" || return 1', '    mv "$state/aside" "$state/previous"\n'):
            with self.subTest(stop):
                self.run_script("--version", "0.1.0-beta.4")
                output = self.run_script("--version", "0.1.0-beta.5", code=1, patch=[(stop, stop.replace("mv ", "false "))])
                self.assertIn("stopped partway", output)
                self.run_script("--version", "0.1.0-beta.5")
                self.assertEqual(self.installed(), "0.1.0-beta.5")
                self.assertIn("beta.4 is back", self.run_script("--rollback"))
                self.assertEqual(self.installed(), "0.1.0-beta.4")

    def test_bad_archives_are_refused(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        self.publish("0.1.0-beta.5", skip=PROGRAMS[2:3])
        self.failing("Could not unpack")
        self.publish("0.1.0-beta.6", extra={f"{TOP}/../../escape.txt": b"x"})
        self.failing("Could not unpack")
        self.assertFalse(list(self.home.rglob("escape.txt")))

    def test_an_interrupted_swap_recovers(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        self.run_script("--version", "0.1.0-beta.4")
        if WINDOWS:
            stops = ["            if (!(Test-Intact $Record)) { throw", "        if ($old) {\n            $old | Add",
                     "            foreach ($name in $newEntries) { Move-Entry"]
            kill = "[Diagnostics.Process]::GetCurrentProcess().Kill(); "
        else:
            stops = ['    if ! mv "$1" "$app"; then', "    settle || return 3\n}\n\nsettle() {", '    mv "$state/aside" "$state/previous"\n']
            kill = "kill -9 $$; "
        for stop in stops:
            with self.subTest(stop):
                script = "install.ps1" if WINDOWS else "install.sh"
                self.assertEqual((SITE / script).read_text(encoding="utf8").count(stop), 1)
                self.run_script("--version", "0.1.0-beta.5", patch=[(stop, kill + stop)],
                                code=4294967295 if WINDOWS else -9)
                output = self.run_script("--version", "0.1.0-beta.5")
                self.assertRegex(output, "interrupted|already installed")
                self.assertEqual(self.installed(), "0.1.0-beta.5")
                self.run_script("--rollback")
                self.assertEqual(self.installed(), "0.1.0-beta.4")

    def test_running_editor_stops_politely(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        self.publish("0.1.0-beta.5")
        editor = self.start(self.bin / PROGRAMS[0])
        for args in ((), ("--uninstall",)):
            self.failing("Pressure One is open", *args, code=2)
        self.assertIsNone(editor.poll())

    @unittest.skipUnless(WINDOWS, "Windows keeps running programs' files")
    def test_connected_agent_survives_an_update(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        self.publish("0.1.0-beta.5")
        client = self.start(self.app / "suhina-cli.exe")
        self.run_script()
        self.assertIsNone(client.poll())
        self.assertEqual(self.installed(), "0.1.0-beta.5")
        kept = next(self.place.glob("rollback-studio-*"))
        self.assertRegex(kept.name, "^rollback-studio-[0-9a-f]{32}$")
        receipt = (self.app / (".clients-" + kept.name.rsplit("-", 1)[1])).read_text()
        self.assertRegex(receipt, rf"(?m)^{client.pid} \d+$")
        self.assertIn("agent is still connected", self.run_script("--uninstall", code=2))

    @unittest.skipUnless(WINDOWS, "only the Windows app replaces itself")
    def test_works_after_the_apps_own_updater(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        # What crates/update does: move each program aside and put the new one in the same folder.
        for name in PROGRAMS:
            (self.app / name).rename(self.app / (name + ".old"))
            (self.app / name).write_bytes(self.program(name, "0.1.0-beta.5"))
        self.publish("0.1.0-beta.5")
        self.run_script()
        self.assertEqual(self.installed(), "0.1.0-beta.5")
        self.run_script("--uninstall")
        self.assertFalse(self.place.exists())

    @unittest.skipUnless(WINDOWS, "Windows marks downloads")
    def test_programs_carry_the_download_mark(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        for name in PROGRAMS:
            with open(f"{self.app / name}:Zone.Identifier") as mark:
                self.assertIn("ZoneId=3", mark.read())

    def test_local_archive_and_quiet(self):
        folder = self.publish("0.1.0-beta.4", listed=False)
        there = self.root / "my downloads"
        shutil.copytree(folder, there)
        output = self.run_script("--archive", there / ASSET, "--quiet", "--dir", self.root / "else where",
                                 PRESSURE_ONE_TEST_FEED="http://127.0.0.1:9")
        inside = f"{TOP}/Contents/MacOS" if MAC else "app"
        self.assertTrue((self.root / "else where" / inside / PROGRAMS[0]).is_file())
        if "sudo apt" not in output:
            self.assertEqual(len(output.strip().splitlines()), 1, output)
        (there / "SHA256SUMS").unlink()
        self.assertIn("Cannot find", self.run_script("--archive", there / ASSET, code=1))

    def test_other_copies_are_left_alone(self):
        self.publish("0.1.0-beta.4")
        self.app.mkdir(parents=True)
        (self.app / "Pressure.txt").write_text("another copy")
        self.assertIn("did not install", self.run_script(code=1))
        self.assertEqual((self.app / "Pressure.txt").read_text(), "another copy")
        if MAC:
            return
        shutil.rmtree(self.place)
        self.entry.parent.mkdir(parents=True, exist_ok=True)
        if WINDOWS:
            subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                            f"$l=(New-Object -ComObject WScript.Shell).CreateShortcut('{self.entry}');"
                            "$l.TargetPath='C:\\Windows\\notepad.exe';$l.Save()"], check=True)
        else:
            self.entry.write_text("[Desktop Entry]\nName=Mine\n")
        before = self.entry.read_bytes()
        self.run_script()
        self.run_script("--uninstall")
        self.assertEqual(self.entry.read_bytes(), before)

    @unittest.skipUnless(MAC, "only macOS marks downloads this way")
    def test_mac_app_carries_the_download_mark_and_a_whole_signature(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        for path in (self.app, *(self.bin / name for name in PROGRAMS)):
            mark = subprocess.check_output(["xattr", "-p", "com.apple.quarantine", path], text=True)
            self.assertRegex(mark, "^0181;")
        subprocess.run(["codesign", "--verify", "--deep", "--strict", self.app], check=True)

    def test_skill_installs_for_both_agents(self):
        self.serve_skill()
        self.run_script("--skill", "all")
        for base in (".claude", ".agents"):
            for source in SKILL.rglob("*"):
                if source.is_file():
                    copy = self.home / base / "skills/pressure-one-setup" / source.relative_to(SKILL)
                    self.assertEqual(digest_of(copy), digest_of(source))
        self.assertFalse(self.place.exists())
        self.assertEqual([p.name for p in (self.home / ".claude/skills").iterdir()], ["pressure-one-setup"])
        # Again, and then a newer one with the script that belongs to it.
        self.run_script("--skill", "all")
        newer = self.feed / "skill/SKILL.md"
        newer.write_bytes(newer.read_bytes() + b"\nnewer\n")
        self.run_script("--skill", "all", patch=self.pins())
        self.assertEqual((self.home / ".claude/skills/pressure-one-setup/SKILL.md").read_bytes(), newer.read_bytes())

    def pins(self):
        """The change that makes the script belong to the skill in the feed."""
        return [(digest_of(SKILL / name), digest_of(self.feed / "skill" / name)) for name in SKILL_FILES
                if digest_of(SKILL / name) != digest_of(self.feed / "skill" / name)]

    def test_skill_files_must_belong_together(self):
        self.serve_skill()
        self.run_script("--skill", "claude")
        before = self.snapshot()
        for name in SKILL_FILES:
            path = self.feed / "skill" / name
            good = path.read_bytes()
            path.write_bytes(good + b"\n")
            with self.subTest(name):
                self.assertIn("do not belong to this version", self.run_script("--skill", "all", code=1))
                self.assertEqual(before, self.snapshot())
            path.write_bytes(good)

    def test_an_identical_copy_from_elsewhere_is_not_taken_over(self):
        self.serve_skill()
        shutil.copytree(SKILL, self.home / ".claude/skills/pressure-one-setup")
        before = self.snapshot()
        self.assertIn("this script did not install it", self.run_script("--skill", "all", code=2))
        self.assertEqual(before, self.snapshot())

    def test_skill_goes_to_the_profile_in_use(self):
        self.serve_skill()
        claude, codex = self.root / "my claude", self.root / "my codex"
        self.run_script("--skill", "all", CLAUDE_CONFIG_DIR=str(claude), CODEX_HOME=str(codex))
        for folder in (claude, codex):
            self.assertTrue((folder / "skills/pressure-one-setup/SKILL.md").is_file())
            self.assertEqual(digest_of(folder / "skills/pressure-one-setup/scripts/setup_mcp.py"),
                             digest_of(SKILL / "scripts/setup_mcp.py"))
        self.assertFalse((self.home / ".claude").exists() or (self.home / ".agents").exists())
        self.assertIn("full path", self.run_script("--skill", "all", code=1, CLAUDE_CONFIG_DIR="somewhere"))

    def test_an_edited_skill_is_never_overwritten(self):
        self.serve_skill()
        self.run_script("--skill", "codex")
        skill = self.home / ".agents/skills/pressure-one-setup"
        text = (skill / "SKILL.md").read_bytes()

        def refused():
            before = self.snapshot()
            self.assertIn("was changed", self.run_script("--skill", "all", code=2))
            self.assertEqual(before, self.snapshot())
        (skill / "SKILL.md").write_bytes(text + b"my own rule\n")
        refused()
        (skill / "SKILL.md").write_bytes(text)
        (skill / "my notes.md").write_text("mine")
        refused()
        (skill / "my notes.md").unlink()
        (skill / ".installed").unlink()
        refused()

    def test_skill_installs_whole_or_not_at_all(self):
        self.serve_skill()
        self.run_script("--skill", "claude")
        (self.feed / "skill/agents/openai.yaml").rename(self.root / "aside.yaml")
        before = self.snapshot()
        self.assertIn("Could not download the whole skill", self.run_script("--skill", "all", code=1))
        self.assertEqual(before, self.snapshot())
        (self.root / "aside.yaml").rename(self.feed / "skill/agents/openai.yaml")
        # The second place cannot be written, so the first keeps what it had.
        (self.home / ".agents").write_text("a file where the folder should be")
        before = self.snapshot()
        self.run_script("--skill", "all", code=1)
        self.assertEqual(before, self.snapshot())
        self.assertEqual([p.name for p in (self.home / ".claude/skills").iterdir()], ["pressure-one-setup"])

    @unittest.skipIf(WINDOWS, "sudo")
    def test_sudo_is_refused_before_anything_else(self):
        self.serve_skill()
        self.publish("0.1.0-beta.4")
        for args in ((), ("--skill", "all"), ("--uninstall",)):
            self.assertIn("without sudo", self.run_script(*args, code=1, SUDO_USER="someone"))
        self.assertEqual(self.snapshot(), {})

    def test_says_where_the_programs_are(self):
        self.publish("0.1.0-beta.4")
        self.publish("0.1.0-beta.5")
        for args in (("--version", "0.1.0-beta.4"), (), (), ("--rollback",)):
            lines = self.run_script(*args).splitlines()
            self.assertIn(f"Programs are in: {self.bin}", lines)

    @unittest.skipUnless(sys.platform == "linux", "desktop entries are a Linux matter")
    def test_desktop_entry_quotes_the_path(self):
        self.publish("0.1.0-beta.4")
        self.run_script()
        self.assertIn(f'Exec="{self.app}/Pressure" %f\n', self.entry.read_text())


@unittest.skipUnless(WINDOWS and CSC.is_file() and shutil.which("pwsh"), "needs PowerShell 7")
class InstallWithPowerShell7(Install):
    shell = "pwsh"


@unittest.skipUnless(sys.platform == "linux" and shutil.which("bash"), "sh is bash on macOS")
class InstallWithBash(Install):
    shell = "bash"


class Scripts(unittest.TestCase):
    def test_scripts_do_not_weaken_the_system(self):
        for name in ("install.ps1", "install.sh"):
            text = (SITE / name).read_text(encoding="utf8")
            self.assertNotRegex(text, r"(?i)ExecutionPolicy|Unblock-File|xattr -(?:r )?-?[cd]\b|spctl|Set-MpPreference|\bsudo -")
        self.assertTrue((SITE / "install.ps1").read_bytes().isascii(), "Windows PowerShell reads it as ANSI")

    def test_scripts_are_pinned_to_this_skill(self):
        # After a change to the skill, put the new hashes in both scripts.
        for script in ("install.ps1", "install.sh"):
            for name in SKILL_FILES:
                self.assertIn(f"{digest_of(SKILL / name)}  {name}", (SITE / script).read_text(encoding="utf8"))

    def test_skill_never_undoes_by_history(self):
        text = (SKILL / "SKILL.md").read_text(encoding="utf8")
        # History undo after a pause could take back the person's own edit.
        self.assertNotRegex("".join(p.read_text(encoding="utf8") for p in SKILL.rglob("*.md")), r"`?edit\.undo`? with")
        self.assertIn("Never use `edit.undo`", text)
        step = text[text.index("## 5."):text.index("## 6.")]
        for rule in ("already at -12", "same track ID", "still -12", "exact earlier level", "Otherwise stop",
                     "they may have moved Hats meanwhile"):
            self.assertIn(rule, step)
        self.assertIn("Programs are in:", text)
        self.assertNotIn("~/.local/share/pressure-one/app", text)

    def test_skill_is_well_formed(self):
        text = (SKILL / "SKILL.md").read_text(encoding="utf8")
        self.assertRegex(text, r"\A---\nname: pressure-one-setup\ndescription: .{40,1024}\n---\n")
        for link in re.findall(r"\]\((?!https?:)([^)]+)\)", text):
            self.assertTrue((SKILL / link).is_file(), link)


if __name__ == "__main__":
    unittest.main()

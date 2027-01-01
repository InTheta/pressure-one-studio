#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Offline smoke tests for trusted Pressure One distributions. Python 3.9+."""
import argparse
import contextlib
import hashlib
import json
import os
import platform
import queue
import re
import secrets
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import zipfile
from pathlib import Path

WIN = os.name == "nt"
MAC = sys.platform == "darwin"
EXE = ".exe" if WIN else ""
PROGRAMS = ("Pressure", "pressure-runtime", "suhina-cli", "suhina-plugin-host", "suhina-lua-runner")
BETA = {
    "win32": "4086c6cbef5d1d0c6afa3f1af081a936cf6e2f7d0bdd1ec84ac64c5e8b476f08",
    "darwin": "86d583606e5b2a349bfe982ae817889ce72cf46bdf77cebc6617d79bc49d9e82",
    "linux": "ac824ca41c6c1d4a230148b8e7d96294caac3043767f9cc87bc2bb5baccf1df6",
}


class Failure(Exception):
    pass


class Skip(Exception):
    pass


def require(condition, message):
    if not condition:
        raise Failure(message)


def digest(path):
    with path.open("rb") as stream:
        h = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            h.update(chunk)
        return h.hexdigest()


def mac_attributes(path):
    return subprocess.check_output(["/usr/bin/xattr", str(path)], timeout=15).decode().splitlines()


def fake_codex_servers(path):
    """Parse only our fixture's two JSON-valued TOML fields, never arbitrary user TOML."""
    servers = {}
    for block in path.read_text(encoding="utf8").split("[mcp_servers.")[1:]:
        name, body = block.split("]", 1)
        require(name not in servers, "duplicate fake server")
        fields = servers[name] = {}
        for line in body.splitlines():
            if line.strip():
                key, raw = line.split("=", 1)
                require(key.strip() in ("args", "command") and key.strip() not in fields, "unexpected fake config")
                fields[key.strip()] = json.loads(raw)
    return servers


def snapshot(folder):
    return {p.relative_to(folder).as_posix(): digest(p) for p in folder.rglob("*") if p.is_file()}


def marked_download(path):
    # GetFileAttributes may return the base file's attributes for a nonexistent
    # NTFS stream. Open the actual stream, treating access errors as failures.
    try:
        with open(str(path) + ":Zone.Identifier", "rb"):
            return True
    except FileNotFoundError:
        return False


def reserved_name(component):
    if hasattr(os.path, "isreserved"):
        return os.path.isreserved(component)
    # Python 3.9-3.12 fallback. Avoid pathlib's deprecated is_reserved on POSIX.
    stem = component.partition(".")[0].rstrip(" ")
    return bool(re.fullmatch(r"CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)[1-9\u00b9\u00b2\u00b3]", stem, re.I))


def unpack(package, dest, expected=None):
    """Always use a private physical copy. Endpoint identity depends on the executable folder."""
    if MAC:
        require("com.apple.quarantine" not in mac_attributes(package), "quarantined input, use an approved build")
    if WIN and package.is_file():
        require(not marked_download(package), "marked download, use an approved build")
    dest.mkdir()
    total = 0

    def write(name, mode, stream):
        nonlocal total
        parts = name.replace("\\", "/").split("/")
        require(all(x not in ("", ".", "..") and ":" not in x and x == x.rstrip(" .")
                    and not reserved_name(x) for x in parts), "unsafe package path")
        path = dest.joinpath(*parts)
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("xb") as target:
            while chunk := stream.read(1 << 20):
                total += len(chunk)
                require(total <= 4 << 30, "oversize package")
                target.write(chunk)
        path.chmod(0o600 | mode & 0o111)

    if package.is_dir():
        require(not dest.is_relative_to(package), "package contains scratch directory")
        for p in package.rglob("*"):
            require(not p.is_symlink() and not getattr(p, "is_junction", lambda: False)()
                    and p.resolve().is_relative_to(package), "linked package entry")
            if p.is_file():
                if MAC:
                    require("com.apple.quarantine" not in mac_attributes(p), "quarantined package member")
                if WIN:
                    require(not marked_download(p), "marked package member")
                with p.open("rb") as stream:
                    write(p.relative_to(package).as_posix(), p.stat().st_mode, stream)
        sha = hashlib.sha256(json.dumps(snapshot(dest), sort_keys=True).encode()).hexdigest()
    else:
        sha = digest(package)
        sums = package.with_name("SHA256SUMS")
        if sums.is_file():
            matches = [s.split()[0] for s in sums.read_text(encoding="utf-8-sig").splitlines()
                       if s.split(maxsplit=1)[1:] in ([package.name], ["*" + package.name])]
            require(matches == [sha], "SHA256SUMS mismatch or missing entry")
        require(not expected or expected.lower() == sha, "SHA-256 mismatch")
        if zipfile.is_zipfile(package):
            with zipfile.ZipFile(package) as archive:
                for entry in archive.infolist():
                    mode = entry.external_attr >> 16
                    require(not stat.S_ISLNK(mode), "linked archive entry")
                    if not entry.is_dir():
                        with archive.open(entry) as stream:
                            write(entry.filename, mode, stream)
        else:
            with tarfile.open(package) as archive:
                for entry in archive:
                    if not entry.isdir():
                        require(entry.isfile(), "non-file archive entry")
                        with archive.extractfile(entry) as stream:
                            write(entry.name.removeprefix("./"), entry.mode, stream)
    require(not expected or expected.lower() == sha, "SHA-256 mismatch")
    return sha


def apple_tool(tool, *args, env):
    # /usr/bin dispatches through xcode-select. A standalone Command Line Tools
    # installation can also be available when Xcode itself is not configured.
    for directory in ("/usr/bin", "/Library/Developer/CommandLineTools/usr/bin"):
        try:
            return subprocess.check_output([directory + "/" + tool, *args], env=env,
                                           stderr=subprocess.PIPE, timeout=15).decode()
        except FileNotFoundError:
            continue
        except subprocess.CalledProcessError as exc:
            detail = (exc.stderr or b"").lower()
            if not any(token in detail for token in (b"license", b"licence", b"xcode-select",
                                                      b"developer path", b"developer directory",
                                                      b"unable to find utility", b"developer tools")):
                raise
    raise Skip("macOS " + tool + " unavailable, check Command Line Tools and DEVELOPER_DIR")


def editors_in(folder):
    # A literal rglob pattern can return paths with the requested spelling on a
    # case-insensitive volume. Enumerate actual directory entries instead.
    return [p for p in folder.rglob("*") if p.name == "Pressure" + EXE and p.is_file()]


def check_binary(path, env):
    require(path.is_file(), "missing " + path.name)
    require(os.access(path, os.X_OK), "not executable " + path.name)
    arch = platform.machine().lower()
    with path.open("rb") as f:
        header = f.read(64)
        if WIN:
            require(header[:2] == b"MZ", "bad PE header")
            f.seek(struct.unpack_from("<I", header, 60)[0])
            pe = f.read(24)
            require(pe[:6] == b"PE\0\0d\x86" and arch in ("amd64", "x86_64"), "expected Windows x64")
            # Resolve imported DLLs without running their initializers.
            optional = f.read(struct.unpack_from("<H", pe, 20)[0])
            require(optional[:2] == b"\x0b\x02", "expected PE32+")
            sections = [struct.unpack_from("<IIII", f.read(40), 8)
                        for _ in range(struct.unpack_from("<H", pe, 6)[0])]

            def offset(rva):
                for _, base, size, start in sections:
                    if base <= rva < base + size:
                        return start + rva - base
                raise Failure("invalid PE import table")

            pos = offset(struct.unpack_from("<I", optional, 120)[0])
            for i in range(4096):
                f.seek(pos + 20 * i)
                name = struct.unpack_from("<I", f.read(20), 12)[0]
                if not name:
                    return
                f.seek(offset(name))
                dll = f.read(256).split(b"\0")[0].decode("ascii").lower()
                require(dll.startswith(("api-ms-", "ext-ms-")) or (path.parent / dll).is_file()
                        or (Path(env["SystemRoot"]) / "System32" / dll).is_file(), "missing DLL for " + path.name)
            raise Failure("unterminated PE imports")
        if MAC:
            import ctypes
            # Validate the container before relying on the installed developer tools.
            magic = int.from_bytes(header[:4], "big")
            require(magic in (0xFEEDFACF, 0xCFFAEDFE, 0xCAFEBABE, 0xBEBAFECA, 0xCAFEBABF, 0xBFBAFECA),
                    "bad Mach-O header")
            cpus = apple_tool("lipo", "-archs", path, env=env).split()
            require(arch in cpus, "wrong Mach-O architecture")
            deps = apple_tool("otool", "-arch", arch, "-L", path, env=env)
            cached = ctypes.CDLL(None)._dyld_shared_cache_contains_path
            cached.argtypes = [ctypes.c_char_p]
            cached.restype = ctypes.c_bool
            for line in deps.splitlines()[1:]:
                dep = line.strip().split(" (compatibility")[0].replace("@executable_path", str(path.parent))
                dep = dep.replace("@loader_path", str(path.parent))
                require(cached(dep.encode()) or Path(dep).is_file(), "unresolved dylib for " + path.name)
        else:
            require(header[:6] == b"\x7fELF\x02\x01" and
                    struct.unpack_from("<H", header, 18)[0] == {"x86_64": 62, "aarch64": 183}.get(arch),
                    "wrong ELF architecture")
            deps = subprocess.check_output(["ldd", path], env=env, timeout=20)
            require(b"not found" not in deps, "missing library for " + path.name)


# Keep the desktop dependencies in sync with site/install.sh linux_libraries.
LINUX_LIBRARIES = {
    "libasound.so.2": "libasound2t64",
    "libdbus-1.so.3": "libdbus-1-3",
    "libssl.so.3": "libssl3t64",
    "libgcc_s.so.1": "libgcc-s1",
    "libEGL.so.1": "libegl1",
    "libGL.so.1": "libgl1",
    "libfontconfig.so.1": "libfontconfig1",
    "libwayland-client.so.0": "libwayland-client0",
    "libwayland-egl.so.1": "libwayland-egl1",
    "libxkbcommon.so.0": "libxkbcommon0",
    "libxkbcommon-x11.so.0": "libxkbcommon-x11-0",
    "libX11.so.6": "libx11-6",
    "libX11-xcb.so.1": "libx11-xcb1",
    "libXcursor.so.1": "libxcursor1",
    "libXi.so.6": "libxi6",
    "libXrender.so.1": "libxrender1",
}


def check_linux_desktop():
    # These libraries can be loaded lazily by the GUI, outside ldd's dependency tree.
    import ctypes
    missing = []
    for library, package in LINUX_LIBRARIES.items():
        try:
            ctypes.CDLL(library)
        except OSError:
            missing.append(f"{library} ({package})")
    require(not missing, "unavailable desktop libraries and Ubuntu packages: " + ", ".join(missing))


def editor_error(log, code, canary):
    """Report bounded diagnostic lines without copying raw logs into CI artifacts."""
    with log.open("rb") as stream:
        stream.seek(max(0, log.stat().st_size - 8192))
        tail = stream.read().decode("utf8", errors="replace").replace(canary, "[redacted]")
    lines = []
    for line in tail.splitlines()[-8:]:
        # Drop entire sensitive lines, including any unquoted value containing spaces.
        if re.search(r"(?i)token|password|secret|api[_-]?key|bearer|authorization|cookie|sk-[\w-]+|"
                     r"[\w.+-]+@[\w.-]+|://|[A-Za-z0-9_=-]{32,}", line):
            line = "[redacted]"
        else:
            # Truncate at paths to avoid leaking the suffix of a path containing spaces.
            line = re.split(r"(?i)(?:[a-z]:)?[/\\]|~[/\\]", line, maxsplit=1)[0]
            line = "".join(c for c in line if c.isprintable()).strip()[:180]
        if line and line not in lines:
            lines.append(line)
    return "editor exit " + str(code) + ", stderr: " + (" | ".join(lines) or "(empty)")


class Suite:
    def __init__(self, args, root):
        self.args, self.root = args, root
        self.key = "sk-or-v1-" + secrets.token_hex(32)
        self.leaked = False
        self.ready = False
        self.meta = {"system": platform.system(), "arch": platform.machine()}
        self.new_profile("profile")

    def new_profile(self, name):
        self.home = self.root / name
        self.home.mkdir()
        self.data = self.home / "data"
        self.work = self.home / "projects"
        self.bin = self.home / "bin"
        for p in (self.work, self.bin, self.data):
            p.mkdir()
        env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "COMSPEC", "PATHEXT",
                                          "DISPLAY", "XAUTHORITY", "LANG", "LC_ALL") if k in os.environ}
        if MAC and os.environ.get("DEVELOPER_DIR"):
            env["DEVELOPER_DIR"] = os.environ["DEVELOPER_DIR"]
        env.update(HOME=str(self.home), USERPROFILE=str(self.home), SUHINA_DATA=str(self.data),
                   OPENROUTER_API_KEY=self.key, PYTHONUTF8="1")
        for name in ("APPDATA", "LOCALAPPDATA", "CODEX_HOME", "CLAUDE_CONFIG_DIR", "TMPDIR",
                     "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR"):
            folder = self.home / name
            folder.mkdir(mode=0o700)
            env[name] = str(folder)
        env["TMP"] = env["TEMP"] = env["TMPDIR"]
        system = str(Path(env["SystemRoot"]) / "System32") if WIN else "/usr/bin:/bin:/usr/sbin:/sbin"
        env["PATH"] = str(self.bin) + os.pathsep + system
        self.env = env

    def scan(self, data):
        if self.key.encode() in data or self.key.encode("utf-16le") in data:
            self.leaked = True
            raise Failure("canary exposed")

    def run(self, *args, codes=(0,), timeout=120):
        self.scan(str(args).encode())
        p = subprocess.run(args, cwd=self.work, env=self.env, capture_output=True,
                           stdin=subprocess.DEVNULL, timeout=timeout)
        self.scan(p.stdout + p.stderr)
        require(p.returncode in codes, Path(args[0]).name + " exit " + str(p.returncode))
        return p

    def package(self):
        src = self.args.package
        folder = self.root / "distribution"
        sha = unpack(src, folder, self.args.sha256)
        self.meta.update(sha256=sha, checksum="verified" if self.args.sha256 or
                         (src.is_file() and src.with_name("SHA256SUMS").exists()) else "computed only")
        editors = editors_in(folder)
        require(len(editors) == 1, "expected one Pressure executable")
        self.editor = editors[0]
        base = self.editor.parent
        resources = base.parent / "Resources" if MAC else base
        for file in ("LICENSE", "NOTICE", "notices", "faust"):
            require((resources / file).exists(), "missing " + file)
        siblings = {p.name: p for p in base.iterdir() if p.is_file()}
        for name in PROGRAMS:
            require(name + EXE in siblings, "missing " + name + EXE)
            check_binary(siblings[name + EXE], self.env)
        self.cli = base / ("suhina-cli" + EXE)
        self.runtime = base / ("pressure-runtime" + EXE)
        version = self.run(self.cli, "--version").stdout.decode().strip()
        require(re.fullmatch(r"suhina-cli \d+\.\d+\.\d+[-+.\w]*", version), "invalid CLI version")
        self.meta["cli_version"] = version.split()[1]
        if sha == BETA[sys.platform]:
            self.meta["release"] = "0.1.0-beta.4"
        elif (resources / "START-HERE.txt").is_file():
            title = (resources / "START-HERE.txt").read_text(encoding="utf-8-sig").splitlines()[0]
            found = re.search(r"\d+\.\d+\.\d+(?: Beta \d+)?", title)
            require(found, "missing package version")
            self.meta["release"] = found.group()
        self.ready = True
        return self.meta["checksum"] + ", " + version

    def demo(self):
        project = self.work / "Demo.p1proj"
        self.run(self.cli, "save", "--demo", "-o", project)
        return project

    def render(self, project, name):
        out = self.work / (name + ".wav")
        self.run(self.cli, "render", project, "-o", out, timeout=300)
        audio(out)
        return digest(out)

    def music(self):
        demo = self.demo()
        before = self.render(demo, "before")
        saved = self.work / "Saved.p1proj"
        with client(self, demo) as cmd:
            edit(cmd)
            cmd("project.save", path=str(saved), copy=True)
        with client(self, saved) as cmd:
            require(cmd("project.info")["tracks"] > 0, "empty reopen")
        require(before == self.render(saved, "after"), "render differs after undo and reopen")
        return "standalone CLI MCP edit, undo, save, reopen, identical audible WAV"

    def terms(self):
        before = snapshot(self.home)
        p = self.run(self.cli, "--install-stems", codes=(1, 2))
        require(b"download was removed" not in p.stderr, "Beta 4 removed the download and has no consent flow")
        require(b"scientific" in p.stderr and b"--accept-terms" in p.stderr, "terms refusal missing")
        require(before == snapshot(self.home), "unconsented install changed files")

    def secrets(self):
        self.run(self.cli, "--version")
        for p in self.root.rglob("*"):
            if p.is_file() and not p.is_relative_to(self.root / "distribution"):
                with p.open("rb") as stream:
                    tail = b""
                    while chunk := stream.read(1 << 20):
                        self.scan(tail + chunk)
                        tail = chunk[-256:]
        require(not self.leaked, "canary previously exposed")
        return "environment canary, captured streams, suite argv and scratch files"


    def splice(self):
        sample = clicks(self.home)
        with client(self, self.demo()) as cmd:
            found = cmd("library.list", folder=str(sample.parent))
            matches = [Path(row["item"]) for row in found["items"] if row["name"] == sample.name]
            require(len(matches) == 1 and matches[0].samefile(sample), "sample absent from library")
            import_sample(cmd, matches[0])
        return "local Splice folder via library.list and clip.addFiles"

    def slicing(self):
        sample = clicks(self.home)
        with client(self, self.demo()) as cmd:
            clip = import_sample(cmd, sample)
            before = cmd("project.clips")
            split = cmd("clip.splitAtTransients", clip=clip["id"])
            ats = split["ats"]
            require(len(ats) == 3 and all(abs(x / clip["length"] - i / 4) < .01
                                          for i, x in enumerate(ats, 1)), "wrong transient boundaries")
            require(len(cmd("project.clips")) == len(before) + 3, "wrong clip count")
            cmd("edit.undo")
            require(before == cmd("project.clips"), "split undo mismatch")
            cmd("track.add", name="Slice Test", device="sampler")
            track = next(t["id"] for t in cmd("project.tracks") if t["name"] == "Slice Test")
            cmd("device.loadSample", track=track, device=0, path=str(sample))
            original = cmd("track.devices", track=track)
            points = [.25, .5, .75]
            reply = cmd("device.setSampleSlices", track=track, device=0, points=points)
            require(reply["points"] == points and cmd("track.devices", track=track)[0]["sample_slices"] == points, "wrong sampler boundaries")
            cmd("edit.undo")
            require(original == cmd("track.devices", track=track), "sampler undo mismatch")

    def cloud(self):
        demo = self.demo()
        project = self.work / "Cloud.p1proj"
        sample = clicks(self.home)
        local = self.work / sample.name
        shutil.copyfile(sample, local)
        with client(self, demo) as cmd:
            import_sample(cmd, local)
            cmd("project.save", path=str(project), copy=True)
            counts = inventory(cmd)
        before = self.render(project, "cloud-before")
        archive = self.work / "transfer.p1copy"
        result = json.loads(self.run(self.runtime, "copy-pack", project, archive).stdout)
        require(result["sha256"] == digest(archive) and result["bytes"] == archive.stat().st_size,
                "pack digest or size mismatch")
        restored = self.restore(archive, result["sha256"])
        require([digest(p) for p in restored.parent.rglob("*.wav")] == [digest(local)], "media mismatch")
        local.unlink()
        with client(self, restored) as cmd:
            require(inventory(cmd) == counts, "restored counts differ")
        require(before == self.render(restored, "cloud-after"), "cloud render mismatch")

    def restore(self, archive, sha):
        target = self.home / "Music/Pressure/Cloud copies"
        require(not target.exists(), "restore folder already exists")
        reply = self.run(self.runtime, "copy-restore", archive, sha)
        restored = Path(json.loads(reply.stdout)["path"]).resolve()
        require(restored.is_relative_to(target.resolve()) and restored.is_file(), "unexpected restore location")
        return restored

    def session(self):
        if not self.args.session_manifest:
            raise Skip("no --session-manifest")
        manifest = self.args.session_manifest
        doc = json.loads(manifest.read_bytes())
        limits = doc["tolerances"]
        require(limits["sample_rate"] == 48000 and limits["channels"] == 2 and limits["frames"] == "exact"
                and limits["alignment"] == "frame zero, no gain adjustment" and limits["archive"] == "repacked SHA256 exact"
                and 0 <= limits["peak_abs_error_max"] <= .0001 and 0 <= limits["rms_error_max"] <= .00001,
                "unexpected session tolerances")
        # Lane 4's original manifest was generated on Windows and has no platform field.
        platform_name = doc.get("platform", "windows").lower()
        require(platform_name in ("windows", "macos", "darwin", "linux"), "unknown reference platform")
        same = platform_name == platform.system().lower() or (MAC and platform_name == "macos")
        results = self.meta["sessions"] = []
        require(doc["sessions"], "empty session manifest")
        for index, spec in enumerate(doc["sessions"]):
            self.new_profile("session-" + str(index))
            row = {"index": index, "status": "pass", "same_platform": same}
            start = time.monotonic()
            try:
                self.compare_session(manifest.parent, spec, limits, same, row)
            except Skip as exc:
                row.update(status="skipped", reason=str(exc))
            except Exception as exc:
                row.update(status="fail", reason=str(exc) if isinstance(exc, Failure) else type(exc).__name__)
            row["seconds"] = round(time.monotonic() - start, 3)
            results.append(row)
            print("Session", index, row["status"], row.get("reason", ""), flush=True)
        require(not any(r["status"] == "fail" for r in results), "session mismatch, see package.sessions")
        if any(r["status"] == "skipped" for r in results):
            raise Skip("partial session coverage, see package.sessions")

    def compare_session(self, base, spec, limits, same, row):
        def verified(field):
            path = (base / spec[field]).resolve()
            require(path.is_relative_to(base) and digest(path) == spec["sha256" if field == "archive" else "render_sha256"], "bad " + field + " hash")
            return path

        source = verified("archive")
        reference = verified("render")
        require(source.stat().st_size == spec["bytes"], "wrong archive length")
        archive = self.work / source.name
        shutil.copyfile(source, archive)
        restored = self.restore(archive, spec["sha256"])
        project = json.loads(restored.read_bytes())["project"]
        row.update(tracks=len(project["tracks"]), clips=sum(len(lane["clips"]) for lane in project["arrangement"]["lanes"]),
                   devices=sum(len(ch["devices"]) for ch in project["channels"]))
        require(all(row[k] == spec[k] for k in ("tracks", "clips", "devices")), "session counts differ")
        repack = self.work / "repacked.p1copy"
        self.run(self.runtime, "copy-pack", restored, repack)
        require(digest(repack) == spec["repacked_sha256"] == spec["sha256"], "session repack differs")
        row["repacked"] = True
        if spec["plugins"]:
            try:
                self.disposable()
            except Skip:
                raise Skip("plug-in render requires disposable VM with matching plug-ins")
        actual = self.work / "observed.wav"
        self.run(self.cli, "render", restored, "--sample-rate", "48000", "-o", actual, timeout=600)
        compare_audio(actual, reference, spec["frames"], limits, same, row)

    def upgrade(self):
        if not self.args.beta4:
            raise Skip("supply --beta4 with the original Beta 4 archive")
        if self.meta["sha256"] == BETA[sys.platform]:
            raise Skip("candidate is Beta 4 itself")
        base = self.root / "previous"
        unpack(self.args.beta4, base, BETA[sys.platform])
        old = next(base.rglob("suhina-cli" + EXE))
        original = self.work / "Original.p1proj"
        self.run(old, "save", "--demo", "-o", original)
        (self.data / "browser.json").write_text('{"folders":[]}', encoding="utf8")
        state = snapshot(self.home)
        self.run(old, "render", original, "-o", "old.wav")
        self.run(self.cli, "save", original, "-o", "upgraded.p1proj")
        upgraded = self.work / "upgraded.p1proj"
        with client(self, upgraded) as cmd:
            require(cmd("project.info")["tracks"] > 0, "empty upgraded project")
        require(self.render(upgraded, "candidate") == digest(self.work / "old.wav"), "upgrade render changed")
        self.run(old, "render", original, "-o", "rollback.wav")
        require(digest(self.work / "old.wav") == digest(self.work / "rollback.wav"), "rollback mismatch")
        require(state.items() <= snapshot(self.home).items(), "original project/profile changed")
        return "CLI compatibility with seeded browser settings and original Beta 4 project"



    def disposable(self):
        # Windows Known Folders, macOS preferences and system keyrings can ignore HOME.
        if not (os.getenv("RUNNER_ENVIRONMENT") == "github-hosted" or self.args.disposable_vm):
            raise Skip("requires disposable VM or hosted runner for OS settings and credentials")

    def setup_check(self):
        if self.meta["sha256"] == BETA[sys.platform]:
            raise Skip("Beta 4 predates setup")
        self.disposable()
        self.setup(check_only=True)

    def setup(self, check_only=False):
        if self.meta["sha256"] == BETA[sys.platform]:
            raise Skip("Beta 4 predates setup")
        fake = Path(__file__).resolve().with_name("fake_client.py")
        for name in ("claude", "codex"):
            shim = self.bin / (name + (".cmd" if WIN else ""))
            prefix, tail = ("@", "%*") if WIN else ("#!/bin/sh\nexec ", '"$@"')
            shim.write_text(f'{prefix}"{sys.executable}" -I "{fake}" {name} {tail}\n', encoding="utf8")
            shim.chmod(0o700)
            require(Path(shutil.which(shim.name, path=self.env["PATH"]) or "").samefile(shim), "fake client not isolated")
        claude = Path(self.env["CLAUDE_CONFIG_DIR"]) / ".claude.json"
        codex = Path(self.env["CODEX_HOME"]) / "config.toml"
        claude.write_bytes(b'{"keep": 42, "mcpServers": {}}\n')
        codex.write_bytes(b'# keep\nmodel = "offline"\n')
        original = claude.read_bytes(), codex.read_bytes()

        def invoke(verb, *flags):
            p = self.run(self.runtime, "setup", verb, *flags, "--json", codes=(0, 2))
            data = json.loads(p.stdout)
            require(data["ok"] == (p.returncode == 0), "inconsistent setup status")
            require(data["schema"] == 1 and data["platform"] == ("windows" if WIN else "macos" if MAC else "linux")
                    and data["version"] and isinstance(data["ok"], bool) and data["steps"], "setup schema")
            for step in data["steps"]:
                require(step["state"] in ("ready", "missing", "changed", "needs_person", "skipped")
                        and step["title"] and isinstance(step["detail"], str)
                        and step["action"]["kind"] in ("none", "command", "open_url", "in_app")
                        and isinstance(step["action"]["value"], str), "invalid or failed setup step")
            if verb == "apply" and "--yes" not in flags:
                require(p.returncode == 2, "missing consent gate")
            return {i["id"]: i["state"] for i in data["steps"]}

        choose = ("--clients", "claude,codex")
        before = snapshot(self.home)
        if check_only:
            states = invoke("check")
            require(states["app.agent_access"] != "ready" and states["claude.cli"] == states["codex.cli"] == "ready",
                    "unexpected access or missing fake clients")
            require(snapshot(self.home) == before, "check changed files")
            return
        require(invoke("plan", *choose)["app.agent_access"] != "ready", "agent access defaulted on")
        terms = self.run(self.runtime, "setup", "plan", "--with", "stems", "--json", codes=(0, 2))
        model = next(i for i in json.loads(terms.stdout)["steps"] if i["id"] == "stems.model")
        require(model["size_bytes"] > 160_000_000 and "scientific" in model["terms"], "missing stem terms")
        invoke("apply", *choose)
        require(snapshot(self.home) == before, "setup changed files before consent")
        invoke("apply", *choose, "--yes")
        after = snapshot(self.home)
        for table in (json.loads(claude.read_bytes())["mcpServers"], fake_codex_servers(codex)):
            for name, exe, args in (("pressure", self.runtime, ["sources"]),
                                    ("pressure_live", self.cli, ["mcp", "--attach"])):
                require(Path(table[name]["command"]).samefile(exe) and table[name]["args"] == args,
                        "wrong MCP registration")
        require(b'"keep": 42' in claude.read_bytes() and codex.read_bytes().startswith(original[1]),
                "unrelated config changed")
        again = invoke("apply", *choose, "--yes")
        require(snapshot(self.home) == after and all(again[c + "." + n] == "ready" for c in ("codex", "claude")
                for n in ("pressure", "pressure_live")), "repeat apply changed files or failed")
        invoke("undo")
        require(original == (claude.read_bytes(), codex.read_bytes()), "undo changed original bytes")
        require(invoke("plan", *choose)["app.agent_access"] != "ready", "setup enabled agent access")

    @contextlib.contextmanager
    def window(self, project=None):
        if not WIN and not MAC:
            check_linux_desktop()
        self.disposable()
        if not WIN and not MAC and not (os.getenv("DISPLAY") and shutil.which("wmctrl")):
            raise Skip("needs X11, window manager and wmctrl")
        args = [self.editor, "--data-dir", self.data]
        if project:
            args.append(project)
        else:
            args.append("--new-instance")
        if not WIN and not MAC:
            args.extend(["--renderer", "glow"])
        errors = self.home / "editor.stderr"
        with (self.home / "editor.log").open("wb") as log, errors.open("wb") as err:
            p = subprocess.Popen(args, cwd=self.work, env=self.env, stdout=log, stderr=err)
        try:
            if WIN:
                ps = Path(self.env["SystemRoot"]) / "System32/WindowsPowerShell/v1.0/powershell.exe"
                def window_action(code):
                    return self.run(ps, "-NoProfile", "-NonInteractive", "-Command",
                                    f"$p=Get-Process -Id {p.pid}; " + code).stdout.strip()
                wait_for(lambda: window_action("$p.Refresh(); if($p.MainWindowHandle -and $p.Responding){'ready'}") == b"ready", p)
            elif MAC:
                script = ('tell application "System Events" to count windows of '
                          f'(first process whose unix id is {p.pid})')
                def visible():
                    reply = self.run("/usr/bin/osascript", "-e", script, codes=(0, 1), timeout=10)
                    return reply.stdout.strip().isdigit() and int(reply.stdout) > 0
                wait_for(visible, p)
            else:
                def window_id():
                    for line in self.run("wmctrl", "-lp").stdout.splitlines():
                        fields = line.split()
                        if len(fields) >= 3 and fields[2] == str(p.pid).encode():
                            return fields[0].decode()
                wid = wait_for(window_id, p)
            yield
            if WIN:
                require(window_action("$p.CloseMainWindow()") == b"True", "window close refused")
            elif MAC:
                self.run("/usr/bin/osascript", "-e", 'tell application "System Events" to perform action "AXPress" '
                         'of (first button whose subrole is "AXCloseButton") of window 1 of '
                         f'(first process whose unix id is {p.pid})')
            else:
                self.run("wmctrl", "-ic", wid)
            require(p.wait(timeout=30) == 0, "unclean editor exit")
        except Exception as exc:
            code = p.poll()
            if code is not None:
                raise Failure(editor_error(errors, code, self.key)) from exc
            raise
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()

    def clean(self):
        with self.window():
            pass

    def attached(self):
        if not self.args.interactive:
            raise Skip("requires --interactive and approval in the isolated editor")
        project = self.demo()
        with self.window(project):
            approve()
            with client(self, project, attached=True) as cmd:
                require(cmd("studio.performance")["running"] is False, "editor transport running")
                night = cmd.open_night_signal()
                before = self.render(night, "attached-before")
                edit(cmd)
                copy = night.with_name("Reopen.p1proj")
                cmd("project.save", path=str(copy), copy=True)
        require(before == self.render(copy, "attached-after"), "attached render mismatch")
        return "Night Signal via approved editor, mute, undo, save and rerender"

    def stems(self):
        if not (self.args.model or self.args.download_model):
            raise Skip("no --model or explicit --download-model")
        project = self.demo()
        self.run(self.cli, "render", project, "-o", "source.wav", "--sample-rate", "44100")
        source = excerpt(self.work / "source.wav", self.args.stem_seconds)
        self.meta["stem_source_seconds"] = self.args.stem_seconds
        settings = (Path(self.env["APPDATA"]) / "Suhina" if WIN else
                    self.home / "Library/Application Support/Suhina" if MAC else
                    Path(self.env["XDG_CONFIG_HOME"]) / "suhina")
        if self.args.model:
            supplied = self.args.model
            if (supplied / "manifest.json").is_file():
                target = settings / "models" / json.loads((supplied / "manifest.json").read_bytes())["id"]
                require(target.resolve().parent == (settings / "models").resolve(), "invalid model id")
            else:
                target = settings / "models"
            target.parent.mkdir(parents=True, exist_ok=True)
            unpack(supplied, target)
        else:
            start = time.monotonic()
            self.run(self.cli, "--install-stems", "--accept-terms", timeout=960)
            self.meta["install_seconds"] = round(time.monotonic() - start, 3)
            installed = settings / "models" / "htdemucs-4"
            sha = digest(installed / "htdemucs_fp16weights.onnx")
            require(sha == "d05c269d0178d2a72ad484b10b11dd370193fc923201c3b27a99f848745db70a",
                    "HTDemucs checksum mismatch")
            self.meta["model_sha256"] = sha
            if self.args.keep_model:
                shutil.copytree(installed, self.args.keep_model)
            print("Model verified", self.meta["install_seconds"], "seconds", flush=True)
        with client(self, project) as cmd:
            models = [m for m in cmd("separation.models")["models"] if m["usable"] and len(m["stems"]) == 4]
            require(len(models) == 1, "expected one usable four-stem model")
            clip = import_sample(cmd, source)
            saved = self.work / "Split.p1proj"
            cmd("project.save", path=str(saved), copy=True)
        with client(self, saved) as cmd:
            require(any(c["id"] == clip["id"] and c["audio_file"] for c in cmd("project.clips")),
                    "saved demo audio missing")
            self.split_args = dict(clip=clip["id"], model=models[0]["id"])
            self.split_profile = self.home
            self.split_env = self.env
            before = set(self.work.rglob("*.wav"))
            start = time.monotonic()
            if WIN:
                initial = cmd.cpu_times()
            print("Starting local separation", flush=True)
            result = cmd("separation.separate", **self.split_args)
            self.meta["split_seconds"] = round(time.monotonic() - start, 3)
            self.meta["seconds_per_audio_second"] = self.meta["split_seconds"] / self.args.stem_seconds
            if WIN:
                final = cmd.cpu_times()
                cpu, idle, total = (end - begin for begin, end in zip(initial, final))
                self.meta.update(cli_peak_working_set_bytes=cmd.peak_windows(),
                                 cli_cpu_seconds=cpu / 1e7, system_busy_percent=100 * (1 - idle / total))
            files = set(self.work.rglob("*.wav")) - before
            require(len(files) == len(result["clips"]) == len(result["tracks"]) == 4, "expected four stems")
            clips = [c for c in cmd("project.clips") if c["id"] in result["clips"]]
            require(len(clips) == 4 and all(c["start"] == clip["start"] and c["length"] == clip["length"]
                                            for c in clips), "stem placement mismatch")
        error = residual(source, files)
        self.meta["stem_relative_rms"] = error
        self.meta["stem_count"] = len(files)
        require(error < .25, "relative stem residual >= 25%")
        for file in files:
            file.unlink()
        self.cancel_ready = True

    def cancel(self):
        if not getattr(self, "cancel_ready", False):
            raise Skip("requires successful stems stage in this run")
        if not self.args.interactive:
            raise Skip("cancellation needs --interactive and editor approval")
        self.home = self.split_profile
        self.work = self.home / "projects"
        self.data = self.home / "data"
        self.env = self.split_env
        # A six-second smoke clip fits in one inference window. Cancellation
        # needs a second window still pending when the first finishes.
        project = self.work / "Cancel.p1proj"
        with client(self, self.work / "Demo.p1proj") as cmd:
            clip = import_sample(cmd, self.work / "source.wav")
            cmd("project.save", path=str(project), copy=True)
        with self.window(project):
            approve()
            with client(self, project, attached=True) as cmd:
                require(not cmd("studio.performance")["running"], "editor transport running")
                before = snapshot(self.work)
                clips = cmd("project.clips")
                require(any(c["id"] == clip["id"] and c["audio_file"] for c in clips), "missing cancellation clip")
                started = cmd.cancel_split(dict(self.split_args, clip=clip["id"]))
                require(clips == cmd("project.clips"), "cancel added clips")
        require(snapshot(self.work) == before, "cancel left files")
        if not started:
            raise Skip("cleanup checked, no completed inference window reported")


def inference_progress(message, token):
    params = message.get("params", {})
    return (message.get("method") == "notifications/progress" and params.get("progressToken") == token
            and 0 < params.get("progress", 0) < params.get("total", 0))


def approve():
    require(input("Enable agents in the disposable editor, press Enter here, then approve its connection. ") == "",
            "approval cancelled")


def wait_for(probe, process):
    end = time.monotonic() + 40
    while time.monotonic() < end and process.poll() is None:
        if result := probe():
            return result
        time.sleep(.2)
    raise Failure("window did not become ready")


def compare_audio(actual, reference, frames, limits, same, row):
    import math
    shape, observed = audio(actual)
    require(shape == (48000, 2, frames * 2), "wrong session rate, channels or frames")
    row["exact_render"] = digest(actual) == digest(reference)
    if row["exact_render"]:
        row.update(peak_error=0, rms_error=0)
        return
    expected_shape, expected = audio(reference)
    require(expected_shape == shape, "reference audio shape differs")
    peak = energy = 0.0
    for x, y in zip(observed, expected):
        delta = abs(x - y)
        peak = max(peak, delta)
        energy += delta * delta
    row.update(peak_error=peak, rms_error=math.sqrt(energy / len(observed)))
    require(not same, "same-platform WAV hash differs")
    require(peak <= limits["peak_abs_error_max"] and row["rms_error"] <= limits["rms_error_max"],
            "cross-platform audio exceeds tolerance")


def residual(source, files):
    import math
    shape, mix = audio(source)
    stems = [audio(p) for p in files]
    require(all(s == shape for s, _ in stems), "stem rate, channels or frame count mismatch")
    error = sum((x - sum(parts)) ** 2 for x, *parts in zip(mix, *(a for _, a in stems)))
    return math.sqrt(error / sum(x*x for x in mix))


def inventory(cmd):
    return len(cmd("project.tracks")), len(cmd("project.clips"))


def edit(cmd):
    before = cmd("project.tracks")
    cmd("track.setMute", tracks=[before[0]["id"]], mute=True)
    require(before != cmd("project.tracks"), "mute had no effect")
    require(cmd("edit.undo")["undone"] and before == cmd("project.tracks"), "undo mismatch")


def clicks(home):
    import math
    import wave
    sample = home / "Documents/Splice/Samples/test-clicks.wav"
    sample.parent.mkdir(parents=True)
    with wave.open(str(sample), "wb") as f:
        f.setparams((1, 2, 48000, 0, "NONE", ""))
        f.writeframes(b"".join(struct.pack("<h", int(24000 * math.sin(t * 2000) * math.exp(-40 * t)))
                               for t in (i / 48000 for i in range(24000))) * 4)
    return sample


def import_sample(cmd, path):
    ids = {c["id"] for c in cmd("project.clips")}
    cmd("clip.addFiles", paths=[str(path)], start=0, warp="off")
    new = [c for c in cmd("project.clips") if c["id"] not in ids]
    require(len(new) == 1 and new[0]["audio_file"], "sample import failed")
    return new[0]


def excerpt(path, seconds):
    """Keep the first complete frames of the demo render in a fresh float WAV."""
    shape, samples = audio(path)
    rate, channels, size = shape
    count = seconds * rate * channels
    require(count <= size, "demo shorter than requested excerpt")
    payload = samples[:count].tobytes()
    header = struct.pack("<4sI4s4sIHHIIHH4sI", b"RIFF", 36 + len(payload), b"WAVE", b"fmt ",
                         16, 3, channels, rate, rate * channels * 4, channels * 4, 32, b"data", len(payload))
    output = path.with_name("excerpt.wav")
    with output.open("xb") as f:
        f.write(header)
        f.write(payload)
    require(audio(output)[0] == (rate, channels, count), "wrong excerpt length")
    return output


def audio(path):
    """Decode the engine's float WAVs and integer stem exports, including extensible WAV."""
    import array
    import math
    with path.open("rb") as f:
        hdr = f.read(12)
        require(hdr[:4] == b"RIFF" and hdr[8:] == b"WAVE", "bad WAV")
        fmt = None
        while True:
            tag, size = struct.unpack("<4sI", f.read(8))
            if tag == b"data":
                break
            if tag == b"fmt ":
                fmt = f.read(size)
            else:
                f.seek(size, 1)
            f.seek(size % 2, 1)
        kind, channels, rate, _, align, bits = struct.unpack_from("<HHIIHH", fmt)
        if kind == 65534:
            kind = struct.unpack_from("<H", fmt, 24)[0]
        code = {(3, 32): "f", (1, 16): "h", (1, 32): "i"}.get((kind, bits))
        require(code and channels and rate and align == channels * bits // 8 and size % align == 0,
                "unsupported WAV format")
        data = array.array(code)
        data.fromfile(f, size // data.itemsize)
        if kind == 1:
            data = array.array("f", (x / (1 << (bits - 1)) for x in data))
        require(data and all(map(math.isfinite, data)) and max(map(abs, data)) > 1e-5, "silent or invalid WAV")
        return (rate, channels, len(data)), data


@contextlib.contextmanager
def client(s, project, attached=False):
    args = ["--attach"] if attached else ["--read-root", s.home, "--write-root", s.home]
    stderr = s.home / "mcp.log"
    with stderr.open("ab") as log:
        p = subprocess.Popen([s.cli, "mcp", *args], env=s.env, cwd=s.work, stdin=subprocess.PIPE,
                             stdout=subprocess.PIPE, stderr=log,
                             creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS if WIN and s.home.name == "stems" else 0)
    lines = queue.Queue()

    def read():
        for line in p.stdout:
            lines.put(line)
        lines.put(None)

    thread = threading.Thread(target=read, daemon=True)
    thread.start()
    seq = 0

    def cpu_times():
        import ctypes
        from ctypes import wintypes
        kernel = ctypes.windll.kernel32
        process = [ctypes.c_ulonglong() for _ in range(4)]
        system = [ctypes.c_ulonglong() for _ in range(3)]
        require(kernel.GetProcessTimes(wintypes.HANDLE(int(p._handle)), *map(ctypes.byref, process))
                and kernel.GetSystemTimes(*map(ctypes.byref, system)), "Windows CPU counters unavailable")
        return process[2].value + process[3].value, system[0].value, system[1].value + system[2].value

    def peak_windows():
        import ctypes
        from ctypes import wintypes
        class Counters(ctypes.Structure):
            _fields_ = [("size", wintypes.DWORD), ("faults", wintypes.DWORD),
                        ("peak", ctypes.c_size_t), ("rest", ctypes.c_size_t * 7)]
        info = Counters()
        info.size = ctypes.sizeof(info)
        require(ctypes.windll.psapi.GetProcessMemoryInfo(wintypes.HANDLE(int(p._handle)),
                ctypes.byref(info), info.size), "could not read child process peak memory")
        return info.peak

    def send(method, params, notify=False):
        nonlocal seq
        seq += 1
        msg = dict(jsonrpc="2.0", method=method, params=params)
        if not notify:
            msg["id"] = seq
        p.stdin.write(json.dumps(msg).encode() + b"\n")
        p.stdin.flush()
        if notify:
            return
        while True:
            line = lines.get(timeout=3600 if params.get("arguments", {}).get("id") == "separation.separate" else 45)
            require(line, "MCP ended before " + method)
            s.scan(line)
            reply = json.loads(line)
            if reply.get("id") == seq:
                require("result" in reply, "MCP protocol error at " + method)
                return reply["result"]

    def call(tool, **args):
        result = send("tools/call", dict(name=tool, arguments=args))
        require(not result.get("isError"), "MCP refused " + args.get("id", tool))
        return json.loads(result["content"][0]["text"])

    target = {}

    def cmd(command, **params):
        return call("command_run", id=command, params=params, **({} if command.startswith("library.") else target))

    try:
        send("initialize", dict(protocolVersion="2025-06-18", capabilities={},
                                clientInfo=dict(name="Pressure E2E", version="1")))
        send("notifications/initialized", {}, True)
        if not attached:
            call("project_open", path=str(project))
        tabs = cmd("project.list")
        info = cmd("project.info")
        require(len(tabs["projects"]) == 1 and tabs["projects"][0]["project"] == tabs["active"]
                and not tabs["projects"][0]["playing"] and info["editor_instance"]
                and Path(info["source"]).samefile(project)
                and Path(tabs["projects"][0]["source"]).samefile(project), "project identity mismatch")
        target.update(project=tabs["active"], expected_target=dict(project=tabs["active"],
                      identity=info["project_id"], source=info["source"], editor=info["editor_instance"]))

        def open_night_signal():
            cmd("studio.demoOpen")
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                listing = call("command_run", id="project.list", params={})
                if listing["active"] != tabs["active"]:
                    break
                time.sleep(.2)
            active = listing["active"]
            rows = [t for t in listing["projects"] if t["project"] == active]
            require(active != tabs["active"] and len(rows) == 1 and not rows[0]["playing"], "demo tab unavailable")
            fresh = call("command_run", id="project.info", params={}, project=active)
            source = Path(fresh["source"]).resolve()
            require(source.is_relative_to(s.data.resolve()) and source.name == "Night Signal.p1proj"
                    and Path(rows[0]["source"]).samefile(source) and fresh["editor_instance"] == info["editor_instance"]
                    and fresh["project_id"] != info["project_id"], "unexpected demo target")
            target.update(project=active, expected_target=dict(project=active, identity=fresh["project_id"],
                          source=fresh["source"], editor=fresh["editor_instance"]))
            require(cmd("studio.demoState")["state"] == "ready" and not cmd("studio.performance")["running"],
                    "demo not ready or playing")
            return source

        cmd.peak_windows = peak_windows
        cmd.cpu_times = cpu_times
        cmd.open_night_signal = open_night_signal

        def cancel_split(args):
            nonlocal seq
            seq += 1
            request = seq
            token = secrets.token_hex(16)
            msg = dict(jsonrpc="2.0", method="tools/call", id=request,
                       params=dict(name="command_run", _meta={"progressToken": token},
                                   arguments=dict(id="separation.separate", params=args, **target)))
            p.stdin.write(json.dumps(msg).encode() + b"\n")
            p.stdin.flush()
            # Only a completed model window proves inference actually ran. A timeout
            # still exercises cancellation and cleanup, but cannot qualify the stage.
            deadline = time.monotonic() + 30
            started = False
            while not started and time.monotonic() < deadline:
                try:
                    line = lines.get(timeout=max(0, deadline - time.monotonic()))
                except queue.Empty:
                    break
                require(line, "connection ended before cancellation")
                s.scan(line)
                message = json.loads(line)
                require(message.get("id") != request, "split ended before cancellation")
                started = inference_progress(message, token)
            send("notifications/cancelled", dict(requestId=request, reason="E2E cancellation"), True)
            return started

        cmd.cancel_split = cancel_split
        yield cmd
    finally:
        try:
            p.stdin.close()
            require(p.wait(timeout=10) == 0 or sys.exc_info()[0], "MCP failed to close")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()
            thread.join(5)
            p.stdout.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("package", "out", "model", "session-manifest", "beta4"):
        parser.add_argument("--" + arg, type=lambda x: Path(x).resolve(), required=arg in ("package", "out"))
    parser.add_argument("--only", help="comma-separated stage ids, package always runs")
    parser.add_argument("--disposable-vm", action="store_true", help="confirm this is a fresh disposable VM with no personal profile, keys or editors")
    parser.add_argument("--interactive", action="store_true", help="prompt for isolated editor approval")
    parser.add_argument("--sha256")
    parser.add_argument("--stem-seconds", type=int, choices=(6, 30), default=6,
                        help="duration of the demo excerpt for local separation")
    parser.add_argument("--download-model", action="store_true",
                        help="accept the author's scientific-purposes-only terms and download HTDemucs (166 MB)")
    parser.add_argument("--keep-model", type=lambda x: Path(x).resolve(), help="new destination for verified download")
    args = parser.parse_args()
    if args.keep_model and (not args.download_model or args.keep_model.exists() or
                            args.keep_model.is_relative_to(args.package)):
        parser.error("--keep-model requires --download-model and a new folder outside the package")
    if args.model and args.download_model:
        parser.error("select only one model source")
    stages = "package clean setup_check setup music attached terms stems cancel slicing splice cloud session upgrade secrets".split()
    chosen = set(args.only.split(",")) if args.only else set(stages)
    if chosen.difference(stages):
        parser.error("valid stages: " + ", ".join(stages))
    if args.out.is_relative_to(args.package):
        parser.error("--out must be outside the package")
    args.out.mkdir(parents=True, exist_ok=True)
    rows = []
    with tempfile.TemporaryDirectory(prefix="pressure-e2e-") as scratch:
        suite = Suite(args, Path(scratch).resolve())
        for name in stages:
            if name != "package" and name not in chosen and not (name == "setup_check" and "setup" in chosen):
                continue
            start = time.monotonic()
            status = "pass"
            try:
                if name != "package":
                    if not suite.ready:
                        raise Skip("package verification failed, execution refused")
                    suite.new_profile(name)
                reason = getattr(suite, name)() or ""
            except Skip as e:
                status, reason = "skipped", str(e)
            except Failure as e:
                status, reason = "fail", str(e)
            except Exception as e:
                import traceback
                status = "fail"
                reason = type(e).__name__ + " at line " + str(traceback.extract_tb(e.__traceback__)[-1].lineno)
            rows.append(dict(id=name, status=status, reason=reason, seconds=round(time.monotonic() - start, 3)))
            print(name, status, reason, flush=True)
        report = dict(package=suite.meta, stages=rows)
    (args.out / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf8")
    skipped = ", ".join(r["id"] for r in rows if r["status"] == "skipped")
    summary = "Skipped: " + (skipped or "none") + "\n" + "\n".join(
        "{id:10} {status:8} {seconds:8.3f}s {reason}".format(**r) for r in rows)
    (args.out / "report.txt").write_text(summary + "\n", encoding="utf8")
    print(summary.splitlines()[0])
    return int(any(r["status"] == "fail" for r in rows))


if __name__ == "__main__":
    sys.exit(main())

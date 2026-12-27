#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Stage Pressure One for Linux or macOS. Signing requires explicit opt-in."""

import argparse
import plistlib
from pathlib import Path
import re
import runpy
import shutil
import subprocess
import sys
import tarfile
import tempfile
from zipfile import ZipFile

pilot = runpy.run_path(str(Path(__file__).with_name("pilot-package.py")))
require, regular, git = (pilot[k] for k in ("require", "regular", "git"))
BINS = ("suhina", "pressure-runtime", "suhina-cli", "suhina-plugin-host", "suhina-lua-runner")
CPU = {"linux": {"x86_64": 62, "arm64": 183},
       "macos": {"x86_64": 0x01000007, "arm64": 0x0100000C}}


def validate(path, system, arch):
    with regular(path).open("rb") as stream:
        header = stream.read(64)
    cpu = CPU[system][arch]
    if system == "linux":
        ok = (header.startswith(b"\x7fELF\x02\x01\x01")
              and int.from_bytes(header[16:18], "little") in (2, 3)
              and header[18:20] == cpu.to_bytes(2, "little"))
    else:
        ok = (header.startswith(b"\xcf\xfa\xed\xfe")
              and header[4:8] == cpu.to_bytes(4, "little")
              and header[12:16] == (2).to_bytes(4, "little"))
    require(len(header) == 64 and ok, f"Invalid {system} {arch} executable header: {path.name}")


def stage(candidate, app, system, arch, version, source):
    mac = system == "macos"
    binaries = app / "Contents/MacOS" if mac else app
    resources = app / "Contents/Resources" if mac else app
    binaries.mkdir(parents=True)
    for name in BINS:
        target = binaries / ("Pressure" if name == "suhina" else name)
        shutil.copyfile(regular(candidate / name), target)
        validate(target, system, arch)
        target.chmod(0o755)
    files = pilot["resources"](source)
    files.pop("PILOT.md", None)
    for name, member in files.items():
        dest = resources / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(source.read(member))
    if mac:
        info = dict(CFBundleExecutable="Pressure", CFBundleDisplayName="Pressure One",
                    CFBundleName="Pressure One", CFBundleIdentifier="com.intheta.pressure-one",
                    CFBundlePackageType="APPL", CFBundleVersion=version,
                    CFBundleShortVersionString=version,
                    NSMicrophoneUsageDescription="Pressure One records and monitors audio inputs.",
                    NSHighResolutionCapable=True,
                    CFBundleDocumentTypes=[dict(CFBundleTypeName="Suhina Project",
                                                CFBundleTypeRole="Editor",
                                                CFBundleTypeExtensions=["suhina"])])
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))


def run(*args):
    subprocess.run(args, check=True)


def sign_mac(app, identity):
    require(identity.startswith("Developer ID Application: "), "Expected a Developer ID Application identity")
    flags = ["codesign", "--force", "--options", "runtime", "--timestamp", "--sign", identity]
    permissions = app.parent / "permissions.plist"
    for name in BINS[1:]:
        helper = app / "Contents/MacOS" / name
        extra = []
        if name == "suhina-plugin-host":
            permissions.write_bytes(plistlib.dumps({"com.apple.security.cs.disable-library-validation": True}))
            extra = ["--entitlements", permissions]
        run(*flags, *extra, helper)
        run("codesign", "--verify", "--strict", helper)
    permissions.write_bytes(plistlib.dumps({"com.apple.security.device.audio-input": True}))
    run(*flags, "--entitlements", permissions, app)
    run("codesign", "--verify", "--deep", "--strict", app)


def package(system, arch, version, candidate, out, signer):
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "Use a numeric three-part version")
    mac = system == "macos"
    require(not signer or sys.platform == ("darwin" if mac else "linux"), "Sign on the target OS")
    require(not out.exists() and not out.is_symlink(), "Output must be new")
    for root in (pilot["ROOT"], candidate, pilot["ROOT"].parent / "PressureStudioMain"):
        require(not out.resolve().is_relative_to(root.resolve()), "Choose isolated output")
    commit = git("rev-parse", "--verify", "HEAD")
    require(not git("status", "--porcelain"), "Use a clean checkout")
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
        work = Path(tmp)
        folder = work / "result"
        folder.mkdir()
        source = folder / "source.zip"
        git("archive", "--format=zip", "--output=" + str(source.resolve()), commit)
        app = work / ("Pressure One.app" if mac else "Pressure-One")
        with ZipFile(source) as archive:
            require(archive.comment == commit.encode() and archive.testzip() is None, "Invalid source archive")
            stage(candidate, app, system, arch, version, archive)
        label = f"pressure-one-{version}-{system}-{arch}"
        if not signer:
            app.rename(folder / app.name)
            (folder / "UNSIGNED.txt").write_text("Unsigned staging rehearsal only.\n")
        elif mac:
            sign_mac(app, signer)
            run("ditto", "-c", "-k", "--keepParent", app, folder / (label + ".zip"))
        else:
            require(re.fullmatch("[0-9a-fA-F]{40}", signer), "Use the full signing key fingerprint")
            with tarfile.open(folder / (label + ".tar.gz"), "x:gz") as tar:
                tar.add(app, arcname=app.name)
        sums = folder / "SHA256SUMS"
        sums.write_text("".join(f"{pilot['digest'](p)}  {p.relative_to(folder).as_posix()}\n"
                                for p in sorted(folder.rglob("*")) if p.is_file()),
                        encoding="utf-8", newline="\n")
        if signer and not mac:
            run("gpg", "--local-user", signer, "--armor", "--detach-sign", sums)
            run("gpg", "--verify", str(sums) + ".asc", sums)
        folder.rename(out)
        print(f"Source commit {commit}. Binary correspondence requires independent verification.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", choices=CPU)
    parser.add_argument("arch", choices=("arm64", "x86_64"))
    parser.add_argument("version")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("out", type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--dry-run", action="store_true")
    mode.add_argument("--sign", metavar="IDENTITY")
    args = parser.parse_args()
    try:
        require(args.dry_run or args.sign, "Missing signing identity")
        package(args.system, args.arch, args.version, args.candidate, args.out, args.sign)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))

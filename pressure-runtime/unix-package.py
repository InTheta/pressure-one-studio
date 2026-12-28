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
    mark = source.read("assets/pressure-one/mark.png")
    if mac:
        # ICNS type ic09 contains a 512 px PNG including the original alpha channel.
        entry = b"ic09" + (8 + len(mark)).to_bytes(4, "big") + mark
        (resources / "Pressure.icns").write_bytes(b"icns" + (8 + len(entry)).to_bytes(4, "big") + entry)
        info = dict(CFBundleIconFile="Pressure.icns", CFBundleExecutable="Pressure", CFBundleDisplayName="Pressure One",
                    CFBundleName="Pressure One", CFBundleIdentifier="com.intheta.pressure-one",
                    CFBundlePackageType="APPL", CFBundleVersion=version,
                    CFBundleShortVersionString=version,
                    NSMicrophoneUsageDescription="Pressure One records and monitors audio inputs.",
                    NSHighResolutionCapable=True,
                    CFBundleDocumentTypes=[dict(CFBundleTypeName="Suhina Project",
                                                CFBundleTypeRole="Editor",
                                                CFBundleTypeExtensions=["suhina"])])
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    else:
        (resources / "pressure-one.png").write_bytes(mark)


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


def installer_root(app, mac, arch, version):
    root = app.parent / "installer-root"
    destination = root / ("Applications/Pressure One.app" if mac else "usr/lib/pressure-one")
    destination.parent.mkdir(parents=True)
    app.rename(destination)
    if not mac:
        control = root / "DEBIAN/control"
        control.parent.mkdir()
        control.write_text(
            f"Package: pressure-one\nVersion: {version}\n"
            f"Architecture: {'amd64' if arch == 'x86_64' else 'arm64'}\n"
            "Section: sound\nPriority: optional\n"
            "Maintainer: Pressure One contributors <17220028+InTheta@users.noreply.github.com>\n"
            "Depends: libc6 (>= 2.35), libasound2 | libasound2t64, libdbus-1-3, libssl3 | libssl3t64\n"
            "Description: Pressure One audio workstation and companion tools\n", newline="\n")
        launcher = root / "usr/bin/pressure-one"
        launcher.parent.mkdir()
        launcher.write_text('#!/bin/sh\nexec /usr/lib/pressure-one/Pressure "$@"\n', newline="\n")
        launcher.chmod(0o755)
        desktop = root / "usr/share/applications/pressure-one.desktop"
        desktop.parent.mkdir(parents=True)
        desktop.write_text("[Desktop Entry]\nType=Application\nName=Pressure One\n"
                           "Exec=/usr/bin/pressure-one\nIcon=/usr/lib/pressure-one/pressure-one.png\nCategories=AudioVideo;Audio;\n", newline="\n")
        docs = root / "usr/share/doc/pressure-one"
        docs.mkdir(parents=True)
        shutil.copyfile(destination / "LICENSE", docs / "copyright")
    for path in [root, *root.rglob("*")]:
        if path.is_dir():
            path.chmod(0o755)
        elif not path.stat().st_mode & 0o111:
            path.chmod(0o644)
    return root


def sign_gpg(path, signer):
    run("gpg", "--local-user", signer, "--armor", "--detach-sign", path)
    run("gpg", "--verify", str(path) + ".asc", path)


def build_installer(root, mac, version, output, identity):
    if mac:
        unsigned = root.parent / "unsigned.pkg"
        run("pkgbuild", "--root", root, "--install-location", "/", "--ownership", "recommended",
            "--identifier", "com.intheta.pressure-one.pkg", "--version", version, unsigned)
        run("productsign", "--sign", identity, "--timestamp", unsigned, output)
        run("pkgutil", "--check-signature", output)
        payload = subprocess.check_output(["pkgutil", "--payload-files", output], text=True)
        entries = {line.removeprefix("./") for line in payload.splitlines()}
        for name in ("Pressure", *BINS[1:]):
            require("Applications/Pressure One.app/Contents/MacOS/" + name in entries,
                    f"Missing installer executable: {name}")
    else:
        run("dpkg-deb", "--root-owner-group", "--build", root, output)
        run("dpkg-deb", "--info", output)
        extracted = root.parent / "extracted"
        run("dpkg-deb", "--extract", output, extracted)
        for file in (root / "usr").rglob("*"):
            if file.is_file():
                copy = extracted / file.relative_to(root)
                require(pilot["digest"](file) == pilot["digest"](copy)
                        and file.stat().st_mode & 0o777 == copy.stat().st_mode & 0o777,
                        f"Debian payload mismatch: {file.name}")
        sign_gpg(output, identity)


def package(system, arch, version, candidate, out, signer, installer=False, installer_sign=None):
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "Use a numeric three-part version")
    mac = system == "macos"
    if installer and mac and signer:
        require(installer_sign and installer_sign.startswith("Developer ID Installer: "),
                "Supply --installer-sign with a Developer ID Installer identity")
    else:
        require(installer_sign is None, "--installer-sign requires a signed macOS installer")
    if signer and not mac:
        require(re.fullmatch("[0-9a-fA-F]{40}", signer), "Use the full signing key fingerprint")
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
        if signer and mac:
            sign_mac(app, signer)
        payload = installer_root(app, mac, arch, version) if installer else app
        if not signer:
            payload.rename(folder / payload.name)
            (folder / "UNSIGNED.txt").write_text("Unsigned staging rehearsal only.\n")
        elif installer:
            output = folder / (label + (".pkg" if mac else ".deb"))
            build_installer(payload, mac, version, output, installer_sign if mac else signer)
        elif mac:
            run("ditto", "-c", "-k", "--keepParent", app, folder / (label + ".zip"))
        else:
            with tarfile.open(folder / (label + ".tar.gz"), "x:gz") as tar:
                tar.add(app, arcname=app.name)
        sums = folder / "SHA256SUMS"
        sums.write_text("".join(f"{pilot['digest'](p)}  {p.relative_to(folder).as_posix()}\n"
                                for p in sorted(folder.rglob("*")) if p.is_file()),
                        encoding="utf-8", newline="\n")
        if signer and not mac:
            sign_gpg(sums, signer)
        folder.rename(out)
        print(f"Source commit {commit}. Binary correspondence requires independent verification.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("system", choices=CPU)
    parser.add_argument("arch", choices=("arm64", "x86_64"))
    parser.add_argument("version")
    parser.add_argument("candidate", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--installer", action="store_true", help="Stage or build a .deb or .pkg")
    parser.add_argument("--installer-sign", metavar="IDENTITY", help="Developer ID Installer identity")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--dry-run", action="store_true")
    mode.add_argument("--sign", metavar="IDENTITY")
    args = parser.parse_args()
    try:
        require(args.dry_run or args.sign, "Missing signing identity")
        package(args.system, args.arch, args.version, args.candidate, args.out, args.sign, args.installer, args.installer_sign)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))

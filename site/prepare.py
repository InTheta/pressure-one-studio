# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Stage the static site from a verified local copy of the published session video."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess


if __package__:
    from .guides import HOST, build_guides, fill, read_release
else:
    from guides import HOST, build_guides, fill, read_release


def domain_name(value):
    """Accept a bare host name such as pressureone.app."""
    label = r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?"
    if len(value) > 253 or not re.fullmatch(rf"(?:{label}\.)+{label}", value):
        raise argparse.ArgumentTypeError(f"expected a host name such as pressureone.app, got {value!r}")
    return value


def set_domain(output, domain):
    """Point the staged copy at a custom domain. The source page stays unchanged."""
    page = output / "index.html"
    html = page.read_bytes()
    page.write_bytes(html.replace(f"https://{HOST}/".encode(), f"https://{domain}/".encode()))
    (output / "CNAME").write_bytes(f"{domain}\n".encode())


REELS = {
    "bring-it": ("Pressure-Studio-Bring-It.mp4", "0d3b125724b854c5a9e0862d2989a2857807d5f75ea978cd09594490ec5d0e41"),
    "orbit": ("Pressure-Studio-Orbit.mp4", "8fea53137c1a225bc68fcf13c583d533f3a2f11e3b1f2752b4b6238586ddf564"),
}


def stage_film(video, output, stem):
    shutil.copyfile(video, output / f"{stem}.mp4")
    # Browsers without H.264/AAC support can play the same edit with VP9/Opus.
    subprocess.run([
        "ffmpeg", "-v", "error", "-y", "-i", str(video), "-map", "0:v:0", "-map", "0:a:0",
        "-map_metadata", "-1", "-vf", "scale=1280:-2", "-c:v", "libvpx-vp9", "-crf", "29",
        "-b:v", "0", "-row-mt", "1", "-threads", "4", "-cpu-used", "5", "-deadline", "good",
        "-c:a", "libopus", "-b:a", "160k", str(output / f"{stem}.webm"),
    ], check=True)


def build(video, output, domain=None, reels=None):
    source = Path(__file__).resolve().parent
    digest = hashlib.sha256(video.read_bytes()).hexdigest()
    if digest != "832dd0861d2394d52b8eddebb4ba8cc69c9eb894d8bc6cb1c822e88514783a4e":
        raise ValueError("Expected Pressure-One-Sunshine-Motel.mp4 from the beta 1 release")
    output.mkdir(parents=True, exist_ok=True)
    for name in ("index.html", "style.css", "player.js", "demo.vtt", "mark.svg",
                 "Manrope-LICENSE.txt", "manrope.woff2", "bring-it.jpg", "orbit.jpg", "bring-it.vtt", "orbit.vtt"):
        shutil.copyfile(source / name, output / name)
    page = output / "index.html"
    page.write_bytes(fill(page.read_bytes().decode("utf8")).encode("utf8"))
    for asset in ("codex.png", "native-desktop-4k.png", "switch-it-4k.png", "spaceman-4k.png",
                  "legends-of-love-4k.png", "night-arrangement.png", "night-create.png", "night-agents.png",
                  "night-master.png", "night-wave.png", "night-artwork.png",
                  "phone-stems.png", "cloud-desktop-4k.png", "cloud-timeline.png", "cloud-midi.png", "cloud-returns.png", "cloud-suno.png"):
        shutil.copyfile(source.parent / "assets/pressure-one" / asset, output / asset)
    stage_film(video, output, "sunshine")
    for stem in ("studio-rain", "studio-flow", "studio-zoom", "studio-split"):
        for ext in ("jpg", "vtt"):
            shutil.copyfile(source / f"{stem}.{ext}", output / f"{stem}.{ext}")
        stage_film(source / f"{stem}.mp4", output, stem)
    for stem, (filename, expected) in REELS.items():
        film = (reels or video.parent) / filename
        if hashlib.sha256(film.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Expected {filename} from the beta 1 release")
        stage_film(film, output, stem)
    # These four-bar passages already include the matched playback trim and delay correction.
    for name, beat in [("mix", 160), ("master", 176)]:
        start = round(beat * 60 * 48000 / 127.68)
        end = start + round(16 * 60 * 48000 / 127.68)
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(video), "-vn",
                        "-af", f"atrim=start_sample={start}:end_sample={end},asetpts=PTS-STARTPTS,afade=t=in:ns=96,afade=t=out:ss={end-start-96}:ns=96",
                        "-c:a", "pcm_s16le", str(output / (name + ".wav"))], check=True)
    (output / ".nojekyll").touch()
    build_guides(output, domain or HOST)
    if domain:
        set_domain(output, domain)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("video", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--domain", type=domain_name,
                        help="write CNAME and use this host for og:image, such as pressureone.app")
    parser.add_argument("--reels", type=Path, help="folder of verified beta 1 MP4s (default: beside video)")
    parser.add_argument("--preview", action="store_true", help="build without the release's file sizes, to look at only")
    args = parser.parse_args()
    if not all(read_release()["bytes"].values()) and not args.preview:
        parser.error("put the sizes of the published files in release.json first, or use --preview")
    build(args.video, args.output, args.domain, args.reels)

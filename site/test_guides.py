# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
import json
from pathlib import Path
import re
import tempfile
import unittest
from xml.etree import ElementTree

if __package__:
    from .guides import GUIDES, HOST, SOURCE, build_guides
    from .prepare import set_domain
else:
    from guides import GUIDES, HOST, SOURCE, build_guides
    from prepare import set_domain


class PublicGuides(unittest.TestCase):
    def test_public_routes(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            build_guides(out)
            root = (SOURCE / "index.html").read_text(encoding="utf8")
            base = f"https://{HOST}/"
            routes = [base]
            for item in GUIDES:
                slug = item["slug"]
                routes.append(base + slug + "/")
                self.assertIn(f'href="/{slug}/"', root)
                self.assertIn(f'id="{item["anchor"]}"', root)
                page = (out / slug / "index.html").read_text(encoding="utf8")
                self.assertEqual(page.count("<h1>"), 1)
                self.assertIn(f'rel="canonical" href="{routes[-1]}"', page)
                schema = json.loads(re.search(r'application/ld\+json">(.*?)</script>', page)[1])
                self.assertEqual(schema["url"], routes[-1])
                self.assertTrue((SOURCE.parent / "assets/pressure-one" / (item["image"] + ".png")).is_file())
            tree = ElementTree.parse(out / "sitemap.xml")
            self.assertEqual(routes, [node.text for node in tree.findall(".//{*}loc")])
            self.assertIn(base + "sitemap.xml", (out / "robots.txt").read_text())
            self.assertFalse((out / "mobile").exists())
            self.assertEqual(len({item["title"] for item in GUIDES}), len(GUIDES))

    def test_public_release_and_handoff(self):
        release = "https://github.com/InTheta/pressure-one-studio/releases/"
        tag = "pressure-one-v0.1.0-beta.2"
        for path in (SOURCE.parent / "README.md", SOURCE / "index.html"):
            with self.subTest(path=path):
                page = path.read_text(encoding="utf8")
                self.assertIn(release + "tag/" + tag, page)
                zips = re.findall(r'https://[^"\s)]+/Pressure-One-Windows-x64.zip', page)
                self.assertEqual(set(zips), {release + f"download/{tag}/Pressure-One-Windows-x64.zip"})
                self.assertIn("macOS and Linux", page)
                self.assertIn("test builds only", page)
                self.assertIn("read-only arrangement preview", page)
                self.assertIn("web mix", page.lower())

    def test_separation_and_cloud_guides(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            build_guides(out)
            cloud = (out / "cloud/index.html").read_text(encoding="utf8")
            self.assertIn("read-only arrangement preview", cloud)
            self.assertIn("Bring mix into Arrange", cloud)
            for path in (out / "stem-splitter/index.html", SOURCE / "index.html", SOURCE.parent / "README.md"):
                with self.subTest(path=path):
                    page = path.read_text(encoding="utf8")
                    self.assertIn("https://github.com/facebookresearch/demucs/issues/327", page)
                    self.assertIn("scientific purposes", page)
                    self.assertIn("Low, Mid and High", page)
                    self.assertIn("without a model", page)
                    self.assertNotRegex(page, r"(?i)htdemucs[^\s]*\.onnx|huggingface\.co/StemSplitio|\bMIT\b.{0,50}(?:model|weights)")

    def test_cloud_walkthroughs_are_packaged_with_captions(self):
        html = (SOURCE / "index.html").read_text(encoding="utf8")
        for stem in ("studio-rain", "studio-flow", "studio-zoom", "studio-split"):
            with self.subTest(stem=stem):
                self.assertIn(f'id="{stem}"', html)
                for ext in ("mp4", "webm", "vtt", "jpg"):
                    self.assertIn(f'"{stem}.{ext}"', html)
                self.assertTrue((SOURCE / f"{stem}.vtt").read_text(encoding="utf8").startswith("WEBVTT"))
                self.assertEqual((SOURCE / f"{stem}.mp4").read_bytes()[4:8], b"ftyp")
                self.assertTrue((SOURCE / f"{stem}.jpg").read_bytes().startswith(b"\xff\xd8"))

    def test_custom_host_is_consistent(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            (out / "index.html").write_bytes((SOURCE / "index.html").read_bytes())
            build_guides(out, "example.org")
            set_domain(out, "example.org")
            self.assertFalse(list(out.glob("google*.html")))
            for path in [*out.rglob("index.html"), out / "sitemap.xml", out / "robots.txt"]:
                page = path.read_text(encoding="utf8")
                self.assertIn("https://example.org/", page)
                self.assertNotIn("https://" + HOST + "/", page)

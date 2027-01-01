# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
import json
from pathlib import Path
import re
import tempfile
import unittest
from xml.etree import ElementTree

if __package__:
    from .guides import FILES, GUIDES, HOST, SOURCE, build_guides, fill, installer_is_public
    from .prepare import set_domain
else:
    from guides import FILES, GUIDES, HOST, SOURCE, build_guides, fill, installer_is_public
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

    def test_setup_page_follows_the_installer(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            build_guides(out)
            self.assertEqual((out / "setup").exists(), installer_is_public())
            build_guides(out, "example.org", setup=True)
            page = (out / "setup/index.html").read_text(encoding="utf8")
            self.assertIn("https://example.org/setup/", (out / "sitemap.xml").read_text())
            self.assertIn('rel="canonical" href="https://example.org/setup/"', page)
            self.assertNotIn(HOST, page)
            ids = re.findall(r'\bid="([^"]+)"', page)
            for target in re.findall(r'href="#([^"]+)"', page):
                self.assertIn(target, ids)
            guide = (SOURCE.parent / "docs/guide/setup.md").read_text(encoding="utf8")
            for command in re.findall(r"<pre[^>]*>(.*?)</pre>", page):
                self.assertIn(command, guide)

    def test_one_file_sets_the_release_everywhere(self):
        source = (SOURCE / "index.html").read_text(encoding="utf8")
        self.assertNotRegex(source, r"pressure-one-v\d")
        release = {"version": "0.2.0-beta.7", "installer": True, "bytes": {name: 83_400_000 for name in FILES.values()}}
        page = fill(source, release)
        self.assertNotRegex(page, r"\{\{|<!--(?:installer|else|end)")
        self.assertIn("Download Pressure One beta 7", page)
        self.assertEqual(page.count("/pressure-one-v0.2.0-beta.7/"), 8 - 1)
        self.assertEqual(page.count("83 MB"), 6)
        self.assertIn("install.sh | sh", page)
        self.assertNotIn("Available with beta 5", page)
        page = fill(source, release | {"installer": False})
        self.assertIn("Available with beta 5", page)
        self.assertNotIn("install.sh", page)
        self.assertNotIn('href="/setup/"', page)
        guide = (SOURCE.parent / "docs/guide/setup.md").read_text(encoding="utf8")
        for command in re.findall(r"<code>((?:irm|curl) .*?)</code>", fill(source, release)):
            self.assertIn(command, guide)

    def test_public_release_and_handoff(self):
        release = "https://github.com/InTheta/pressure-one-studio/releases/"
        version = json.loads((SOURCE / "release.json").read_text(encoding="utf8"))["version"]
        tag = "pressure-one-v" + version
        assets = {
            "Pressure-One-Windows-x64.zip": ("Windows x64", "Unsigned portable", "Get-FileHash"),
            "Pressure-One-macOS-universal.zip": ("Apple silicon", "not notarized", "shasum -a 256"),
            "Pressure-One-Linux-x86_64.tar.gz": ("Ubuntu 24.04", "tar.gz", "sha256sum"),
        }
        html = fill((SOURCE / "index.html").read_text(encoding="utf8"))
        schema = json.loads(re.search(r'application/ld\+json">(.*?)</script>', html, re.S)[1])
        self.assertEqual(schema["softwareVersion"], version)
        self.assertIn('aria-labelledby="get-title"', html)
        self.assertIn('id="get-title"', html)
        self.assertIn("Pressure-One-Sunshine-Motel.mp4", html)
        self.assertIn("Measured on Windows x64 · beta 2", html)
        prefix = release + "download/" + tag + "/"
        # The page links each download twice, at the top and in the download section.
        for page, links in ((html, 2), ((SOURCE.parent / "README.md").read_text(encoding="utf8"), 1)):
            self.assertIn(release + "tag/" + tag, page)
            self.assertEqual(page.count(prefix + "SHA256SUMS"), 1)
            self.assertNotIn("pressure-one-v0.1.0-beta.2/", page)
            self.assertIn("Open Night Signal demo", page)
            self.assertIn("read-only arrangement preview", page)
            self.assertIn("web mix", page.lower())
            self.assertTrue(schema["operatingSystem"])
            self.assertEqual(page.count(prefix), links * len(schema["operatingSystem"]) + 1)
            for filename, (label, warning, command) in assets.items():
                enabled = any(label in os for os in schema["operatingSystem"])
                self.assertEqual(page.count(prefix + filename), links * enabled)
                if enabled:
                    self.assertIn(warning, page)
                    self.assertIn(command, page)
                else:
                    self.assertNotIn(filename, page)

    def test_separation_and_cloud_guides(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            build_guides(out)
            cloud = (out / "cloud/index.html").read_text(encoding="utf8")
            self.assertIn("read-only arrangement preview", cloud)
            doc = (SOURCE.parent / "docs/guide/cloud-studio.md").read_text(encoding="utf8")
            for text in (cloud, doc):
                self.assertIn("Bring mix into Arrange", text)
                self.assertIn("Open mix in new tab", text)
                self.assertIn("10 MiB and six minutes combined", text)
                self.assertIn("Review MP3…", text)
                self.assertIn("read-only arrangement preview", text)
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

    def test_routes_and_agent_accounts_are_explained(self):
        html = fill((SOURCE / "index.html").read_text(encoding="utf8"))
        ids = re.findall(r'\bid="([^"]+)"', html)
        self.assertEqual(len(ids), len(set(ids)))
        for target in re.findall(r'(?:href="#|aria-controls="|aria-labelledby="|aria-describedby="|data-reel=")([^"]+)"', html):
            self.assertIn(target, ids)
        # The first route is on the page without the script. The tab bar appears with it.
        self.assertRegex(html, r'role="tablist"[^>]* hidden>')
        self.assertNotRegex(html, r'class="route"[^>]* hidden')
        self.assertLess(html.index('id="deck"'), html.index('id="anywhere"'))
        agents = html[html.index('id="agents"'):html.index('<section id="session"')]
        for text in ("API-key sign-ins don’t work here", "Desktop generates · Cloud Studio drafts",
                     "No video track on either timeline", "haven’t finished testing paid Suno, Lyria and video"):
            self.assertIn(text, agents)
        anywhere = html[html.index('id="anywhere"'):html.index('id="agents"')]
        for text in ("8 copies, up to 192 MiB each and 1 GiB", "read-only preview", "without end-to-end encryption",
                     "haven’t finished the same check on a Mac"):
            self.assertIn(text, anywhere)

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

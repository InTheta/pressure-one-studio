# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build static, crawlable production guides from reviewed copy. No account routes."""
from html import escape
import json
from pathlib import Path
import re

SOURCE = Path(__file__).parent
HOST = "www.pressureone.app"
REPO = "https://github.com/InTheta/pressure-one-studio/releases/"
FILES = {"windows": "Pressure-One-Windows-x64.zip", "mac": "Pressure-One-macOS-universal.zip",
         "linux": "Pressure-One-Linux-x86_64.tar.gz"}


def read_release():
    return json.loads((SOURCE / "release.json").read_text(encoding="utf8"))


def wording(release=None):
    """The sentences that depend on a switch in release.json: what the cloud service offers today, and
    how the stem model is offered. They are written once, in wording.json."""
    release = release or read_release()
    words = json.loads((SOURCE / "wording.json").read_text(encoding="utf8"))
    return {name: choices[release["stems" if name.startswith("stems") else "cloud"]] for name, choices in words.items()}


MARK = re.compile(r"(<!-- wording:(\w+) -->)(.*?)(<!-- /wording -->)", re.S)
DOCUMENTS = ("README.md", "docs/guide/setup.md", "docs/guide/cloud-studio.md")


def update_documents(root=SOURCE.parent, release=None):
    """Put the chosen sentences into the marked places of the README and the guides."""
    words = wording(release)
    for name in DOCUMENTS:
        path = root / name
        text = path.read_bytes().decode("utf8")
        path.write_bytes(MARK.sub(lambda m: m[1] + words[m[2]] + m[4], text).encode("utf8"))


def fill(text, release=None):
    """Put the version, links, sizes and switched sentences from release.json into a page.

    `installer` says whether the one-line installer and the setup page are public. A page can hold
    two versions of a passage: <!--installer-->public<!--else-->not yet<!--end-->. `cloud` does the
    same for what the deployed cloud service offers, with <!--cloud-->.
    """
    release = release or read_release()
    version = release["version"]
    values = {"version": version, "beta": re.sub(r"^.*-(beta|rc)\.", r"\1 ", version),
              "notes": REPO + "tag/pressure-one-v" + version}
    base = REPO + "download/pressure-one-v" + version + "/"
    values["sums"] = base + "SHA256SUMS"
    for system, name in FILES.items():
        values[system] = base + name
        size = release["bytes"][name]
        values[system + "_size"] = f"{size / 1e6:.0f} MB" if size else "size to come"
    for name, sentence in wording(release).items():
        values[name] = re.sub(r"\*\*(.+?)\*\*", r"<b>\1</b>", sentence)
    shown = {"installer": release["installer"], "cloud": release["cloud"] == "live"}
    text = re.sub(r"<!--(installer|cloud)-->(.*?)<!--else-->(.*?)<!--end-->",
                  lambda m: m[2] if shown[m[1]] else m[3], text, flags=re.S)
    return re.sub(r"\{\{(\w+)\}\}", lambda m: values[m[1]], text)


def installer_is_public():
    return read_release()["installer"]


GUIDES = json.loads(fill((SOURCE / "guides.json").read_text(encoding="utf8")))
CAPTIONS = {
    "night-arrangement": "MIDI tracks and clips on the arrangement grid",
    "night-agents": "A mix request in the agent workspace",
    "night-master": "Mastering tools on the Main channel",
    "night-wave": "Audio waveforms and MIDI notes in the browser",
    "night-create": "Song draft controls under the clip launcher",
    "night-artwork": "Local sample packs in Image view",
    "cloud-desktop-4k": "Sunshine Motel in Cloud Studio with five track excerpts and the mixer",
    "cloud-timeline": "Integrated Cloud Studio timeline with bar/beat ruler, Main waveform and mixer",
    "cloud-midi": "Cloud Studio Pattern editor with piano roll and MIDI import",
    "cloud-returns": "Cloud Studio Mixer with shared Reverb and Delay returns",
    "cloud-suno": "Cloud Studio Suno library browser and floating Pressure Agent prompt",
}


def link(item):
    return f'<a href="/{item["slug"]}/">{escape(item["title"])} <span aria-hidden="true">↗</span></a>'


# A next step should follow the task, even if the catalogue is reordered.
RELATED = {
    "choose-open-source-daw": ("open-source-daw", "ableton-live-alternatives", "audio-plugins"),
    "suno-stems": ("create-ai-music", "ableton-alternative", "stem-splitter"),
    "logic-splice": ("sample-browser", "logic-pro-workflow", "music-production"),
    "ableton-live-alternatives": ("ableton-alternative", "choose-open-source-daw", "daw-mcp"),
    "get-started": ("music-production", "daw-mcp", "open-source-daw"),
    "open-source-daw": ("choose-open-source-daw", "ableton-alternative", "audio-plugins"),
    "music-production": ("sample-browser", "audio-plugins", "ai-mastering"),
    "cloud": ("get-started", "music-production", "create-ai-music"),
    "daw-mcp": ("get-started", "agentic-music-production", "ai-mastering"),
    "agentic-music-production": ("daw-mcp", "create-ai-music", "music-production"),
    "create-ai-music": ("suno-stems", "stem-splitter", "sample-browser"),
    "ableton-alternative": ("ableton-live-alternatives", "music-production", "audio-plugins"),
    "logic-pro-workflow": ("music-production", "ableton-alternative", "ai-mastering"),
    "sample-browser": ("logic-splice", "stem-splitter", "create-ai-music"),
    "audio-plugins": ("open-source-daw", "music-production", "ai-mastering"),
    "stem-splitter": ("sample-browser", "music-production", "ai-mastering"),
    "ai-mastering": ("audio-plugins", "agentic-music-production", "cloud"),
}


def render(item, related, base, setup):
    slug = item["slug"]
    title = escape(item["title"])
    page_title = title if "Pressure One" in title else title + " | Pressure One"
    desc = escape(item["summary"])
    url = base + slug + "/"
    image = item["image"]
    alt = CAPTIONS[image]
    schema = {"@context": "https://schema.org", "@type": "Article", "headline": item["title"],
              "description": item["summary"], "image": base + image + ".png", "url": url,
              "mainEntityOfPage": url, "inLanguage": "en",
              "author": {"@type": "Organization", "name": "Pressure One", "url": base}}
    sections = "".join(
        f'<section id="step-{i}"><h2>{escape(name)}</h2><p>{escape(body)}</p></section>'
        for i, (name, body) in enumerate(item["sections"], 1)
    )
    schema["articleSection"] = [name for name, _ in item["sections"]]
    schema["about"] = {"@type": "SoftwareApplication", "@id": base + "#app", "name": "Pressure One"}
    action = '<a href="/#get">Get the desktop beta</a>'
    if slug == "cloud":
        action = '<a href="https://mobile.pressureone.app/">Open the cloud editor</a>'
    elif slug == "daw-mcp":
        action = '<a href="https://github.com/InTheta/pressure-one-studio/blob/pressure/docs/mcp.md">Read the MCP reference</a>'
    elif slug == "logic-pro-workflow":
        action = '<a href="https://support.apple.com/guide/logicpro/lgcpb27f70f9/mac">Track export in Logic Pro</a>'
    elif slug == "get-started" and setup:
        action = '<a href="/setup/">Install Pressure One</a>'
    elif slug == "agentic-music-production":
        action = '<a href="/daw-mcp/">Set up DAW control with MCP</a>'
    elif slug == "stem-splitter":
        action = '<a href="https://github.com/facebookresearch/demucs/issues/327">Demucs maintainer’s statement on weights</a>'
    if slug == "daw-mcp" and setup:
        action += '<a href="/setup/#agent">Set up with an agent</a>'
    if slug == "logic-pro-workflow":
        action += '<a href="https://support.apple.com/guide/logicpro/lgcpdf6a3851/mac">Standard MIDI files in Logic Pro</a>'
    if slug in ("daw-mcp", "agentic-music-production", "ai-mastering"):
        action += '<a href="/watch/sunshine-motel/">Watch Codex edit a mix</a>'
    preview_label = "Cloud Studio preview" if image.startswith("cloud-") else "Desktop source preview with sample data"
    return f"""<!doctype html>
<html lang="en"><head>
<meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{page_title}</title>
<meta name="description" content="{desc}">
<link rel="canonical" href="{url}"><link rel="icon" href="/mark.svg">
<meta property="og:type" content="article"><meta property="og:url" content="{url}">
<meta property="og:title" content="{page_title}"><meta property="og:description" content="{desc}">
<meta property="og:image" content="{base}{image}.png"><meta property="og:image:alt" content="{alt}">
<meta property="og:site_name" content="Pressure One"><meta name="twitter:card" content="summary_large_image">
<meta name="robots" content="max-image-preview:large">
<link rel="stylesheet" href="/style.css">
<script type="application/ld+json">{json.dumps(schema)}</script></head>
<body class="guide"><header><nav class="wrap" aria-label="Main">
<a class="brand" href="/"><img width="36" height="36" src="/mark.svg" alt="">Pressure One</a>
<a href="/#guides">All guides</a></nav></header>
<main class="wrap"><article><div class="intro"><div>
<span class="cap-kicker">{escape(item['edition'])}</span><h1>{title}</h1>
<p>{desc}</p><div class="go">{action}<a href="/#{item['anchor']}">See the workflow</a></div>
</div><figure><a href="/{image}.png"><img src="/{image}.png" alt="{alt}"></a>
<figcaption>{alt} · {preview_label}</figcaption></figure></div>
<div class="recipe">{sections}</div></article>
<aside><h2>Keep exploring</h2><div class="guide-links">{''.join(map(link, related))}</div></aside>
</main><footer class="wrap"><a href="/">Pressure One</a><a href="/#compare">Compare features</a>
<a href="https://github.com/InTheta/pressure-one-studio/tree/pressure">Source code</a></footer></body></html>
"""


def build_guides(output, host=HOST, setup=None):
    # The setup page goes public together with the installer it describes.
    setup = installer_is_public() if setup is None else setup
    base = "https://" + host + "/"
    slugs = [g["slug"] for g in GUIDES]
    if len(set(slugs)) != len(slugs) or any(not re.fullmatch("[a-z0-9-]+", s) for s in slugs):
        raise ValueError("Invalid guide slug")
    by_slug = dict(zip(slugs, GUIDES))
    for guide in GUIDES:
        target = output / guide["slug"]
        target.mkdir(exist_ok=True)
        related = [by_slug[slug] for slug in RELATED[guide["slug"]]]
        html = render(guide, related, base, setup)
        (target / "index.html").write_text(html, encoding="utf8")
    if setup:
        slugs.append("setup")
        page = (SOURCE / "setup.html").read_text(encoding="utf8")
        (output / "setup").mkdir(exist_ok=True)
        (output / "setup/index.html").write_text(fill(page).replace(f"https://{HOST}/", base), encoding="utf8")
    watch = "watch/sunshine-motel"
    folder = output / watch
    folder.mkdir(parents=True, exist_ok=True)
    page = (SOURCE / "watch.html").read_text(encoding="utf8").replace(f"https://{HOST}/", base)
    (folder / "index.html").write_text(page, encoding="utf8")
    urls = [base] + [base + slug + "/" for slug in slugs]
    video = json.loads(re.search(r'application/ld\+json">(.*?)</script>', page, re.S)[1])
    if video["url"] != base + watch + "/":
        raise ValueError("Unexpected demo canonical")
    xml = '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:video="http://www.google.com/schemas/sitemap-video/1.1">\n'
    xml += "".join(f"  <url><loc>{url}</loc></url>\n" for url in urls)
    xml += (
        f'  <url><loc>{escape(video["url"])}</loc><video:video>'
        f'<video:thumbnail_loc>{escape(video["thumbnailUrl"])}</video:thumbnail_loc>'
        f'<video:title>{escape(video["name"])}</video:title>'
        f'<video:description>{escape(video["description"])}</video:description>'
        f'<video:content_loc>{escape(video["contentUrl"])}</video:content_loc>'
        f'<video:publication_date>{video["uploadDate"]}</video:publication_date>'
        '</video:video></url>\n'
    )
    (output / "sitemap.xml").write_text(xml + "</urlset>\n", encoding="utf8")
    (output / "robots.txt").write_text(f"User-agent: *\nAllow: /\nSitemap: {base}sitemap.xml\n", encoding="utf8")
    verification = output / "google0011c95d61a301cb.html"
    if host == HOST:
        verification.write_bytes((SOURCE / verification.name).read_bytes())


if __name__ == "__main__":
    update_documents()

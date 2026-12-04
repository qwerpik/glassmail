#!/usr/bin/env python3
"""Draws the README's banner, buttons, badges, section headings and feature
cards in Origami's own colours, font and shapes, light and dark, as PNGs in
assets/readme/{light,dark}/. Needs chromium.

    python3 design/readme.py
"""

import os
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "assets" / "readme"
ICON = (ROOT / "design" / "icon.svg").read_text()

HEAD = f"""<!doctype html><html data-theme="{{theme}}"><head><meta charset="utf-8">
<link rel="stylesheet" href="file://{ROOT}/styles/tokens.css">
<style>
@font-face {{ font-family: "Google Sans Flex"; src: url("file://{ROOT}/public/fonts/GoogleSansFlex-latin-ext.woff2") format("woff2"); font-weight: 1 1000; font-stretch: 25% 151%; }}
@font-face {{ font-family: "Google Sans Flex"; src: url("file://{ROOT}/public/fonts/GoogleSansFlex-latin.woff2") format("woff2"); font-weight: 1 1000; font-stretch: 25% 151%; unicode-range: U+0000-00FF, U+2000-206F; }}
html, body {{ margin: 0; background: transparent; }}
body {{ font-family: "Google Sans Flex", sans-serif; color: var(--on-surface); font-variation-settings: "ROND" 100; }}
.shape {{ display: block; }}
</style></head><body>"""

SHAPES = {
    "cookie": "var(--shape-cookie-9)",
    "flower": "var(--shape-flower)",
    "clover": "var(--shape-clover-4)",
    "sunny": "var(--shape-sunny)",
    "cookie6": "var(--shape-cookie-6)",
    "burst": "var(--shape-burst)",
    "circle": "var(--shape-circle)",
    "pentagon": "var(--shape-pentagon)",
}


def shape(kind, size, hue, rotate=0, extra=""):
    return (f'<span class="shape" style="width:{size}px;height:{size}px;background:var(--hue-{hue});'
            f'clip-path:{SHAPES[kind]};rotate:{rotate}deg;{extra}"></span>')


def render(name, theme, width, height, body):
    html = HEAD.replace("{theme}", theme) + body + "</body></html>"
    out = OUT / theme / f"{name}.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile("w", suffix=".html", delete=False) as f:
        f.write(html)
        page = f.name
    subprocess.run(
        ["chromium", "--headless=new", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
         "--force-device-scale-factor=2", "--default-background-color=00000000",
         f"--window-size={width},{height}", f"--screenshot={out}", f"file://{page}"],
        check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60,
    )
    os.unlink(page)


def banner(theme):
    body = f"""
<div style="position:relative;width:1280px;height:340px;border-radius:40px;overflow:hidden;background:var(--surface-container-high)">
  <div style="position:absolute;right:-70px;top:-90px">{shape("cookie", 330, 0, 12)}</div>
  <div style="position:absolute;right:250px;bottom:-110px">{shape("sunny", 250, 1, 20)}</div>
  <div style="position:absolute;right:150px;top:150px">{shape("flower", 150, 5, -8)}</div>
  <div style="position:absolute;right:360px;top:36px">{shape("clover", 96, 2, 30)}</div>
  <div style="position:absolute;left:70px;top:58px;width:120px;height:120px">{ICON.replace('<svg ', '<svg width="120" height="120" ', 1)}</div>
  <div style="position:absolute;left:66px;top:178px;font-size:96px;line-height:1;font-weight:800;letter-spacing:-1px">Origami</div>
  <div style="position:absolute;left:72px;top:288px;font-size:24px;font-weight:500;color:var(--on-surface-variant)">Your mail, in bold colour. No ads, no tracking.</div>
</div>"""
    render("banner", theme, 1280, 340, body)


def button(theme, name, text, kind, glyph=""):
    styles = {
        "filled": "background:var(--primary);color:var(--on-primary)",
        "tonal": "background:var(--secondary-container);color:var(--on-secondary-container)",
        "outlined": "box-shadow:inset 0 0 0 2px var(--outline-variant);color:var(--on-surface-variant)",
    }[kind]
    width = 40 + len(text) * 11 + (34 if glyph else 0)
    body = f"""<div style="display:inline-flex;align-items:center;gap:10px;height:48px;padding:0 24px;border-radius:24px;box-sizing:border-box;width:{width}px;justify-content:center;{styles};font-size:18px;font-weight:700">{glyph}<span>{text}</span></div>"""
    render(name, theme, width, 48, body)


def badge(theme, name, text, hue):
    width = 28 + len(text) * 8
    body = f"""<div style="display:inline-flex;align-items:center;justify-content:center;height:26px;width:{width}px;border-radius:13px;background:var(--hue-{hue});color:var(--on-hue-{hue});font-size:13px;font-weight:700">{text}</div>"""
    render(name, theme, width, 26, body)


def heading(theme, name, text, kind, hue):
    body = f"""<div style="display:flex;align-items:center;gap:18px;width:1280px;height:84px">{shape(kind, 52, hue, 15)}<span style="font-size:46px;font-weight:800;letter-spacing:-0.5px">{text}</span></div>"""
    render(name, theme, 1280, 84, body)


def card(theme, name, title, text, kind, hue):
    body = f"""
<div style="width:620px;height:270px;border-radius:32px;background:var(--surface-container-high);box-sizing:border-box;padding:30px 36px">
  {shape(kind, 64, hue, 18)}
  <div style="font-size:30px;line-height:36px;font-weight:800;margin:18px 0 10px">{title}</div>
  <div style="font-size:20px;line-height:29px;color:var(--on-surface-variant);width:540px">{text}</div>
</div>"""
    render(name, theme, 620, 270, body)


DOWNLOAD = '<svg width="20" height="20" viewBox="0 -960 960 960" fill="currentColor"><path d="M480-320 280-520l56-58 104 104v-326h80v326l104-104 56 58-200 200ZM240-160q-33 0-56.5-23.5T160-240v-120h80v120h480v-120h80v120q0 33-23.5 56.5T720-160H240Z"/></svg>'

CARDS = [
    ("card-setup", "Set up in seconds", "Type your email and password. Origami finds the servers and checks both ways before it saves.", "cookie", 0),
    ("card-accounts", "All your accounts", "Every address one click or Ctrl+1 to 9 away, or every inbox together in one list.", "flower", 6),
    ("card-encryption", "Encrypted mail", "OpenPGP built in. Keys arrive with people's mail, and mail goes out encrypted when it can.", "clover", 2),
    ("card-sync", "In step everywhere", "IMAP changes go both ways, offline changes wait, and Android checks mail in the background.", "sunny", 7),
    ("card-search", "Finds anything", "Search every folder by the start of a word, accents or not, with from:, has:attachment and more.", "cookie6", 3),
    ("card-yours", "Yours, not ours", "No account, no ads, no tracking. Mail stays on your device, and pictures from the web wait for you.", "burst", 4),
]

for theme in ("light", "dark"):
    banner(theme)
    button(theme, "btn-download", "Download", "filled", DOWNLOAD)
    button(theme, "btn-changelog", "What's new", "tonal")
    button(theme, "btn-privacy", "Privacy", "tonal")
    button(theme, "btn-play", "Google Play soon", "outlined")
    for name, text, hue in [("badge-noads", "No ads, no tracking", 2), ("badge-encrypted", "Encrypted mail", 6),
                            ("badge-m3e", "Material 3 Expressive", 5), ("badge-platforms", "Linux · Windows · Android", 0),
                            ("badge-agpl", "AGPL-3.0", 3), ("badge-lang", "English · Polski", 1)]:
        badge(theme, name, text, hue)
    for name, text, kind, hue in [("h-screenshots", "Screenshots", "sunny", 1), ("h-features", "Features", "flower", 5),
                                  ("h-download", "Download", "cookie", 0), ("h-build", "Build from source", "clover", 2),
                                  ("h-faq", "Questions", "cookie6", 3)]:
        heading(theme, name, text, kind, hue)
    for args in CARDS:
        card(theme, *args)
print("done:", sorted(p.name for p in (OUT / "light").iterdir()))

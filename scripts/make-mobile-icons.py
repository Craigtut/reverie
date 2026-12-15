#!/usr/bin/env python3
"""make-mobile-icons.py - build the phone and tablet app icons from the brand mark.

The macOS icon bakes in its squircle, rim and transparent margin. iOS and
Android apply their own masks, so they need different sources:

  branding/mobile/ios.png               1024 px, full bleed, opaque (iOS masks it)
  branding/mobile/android-background.png  adaptive icon background layer
  branding/mobile/android-foreground.png  the mark, sized to the adaptive safe zone
  branding/mobile/android-monochrome.png  the mark alone, for Android themed icons
  branding/mobile/icon.json             the manifest `tauri icon` reads

Then runs `tauri icon` for apps/mobile, which writes the Android mipmaps and the
iOS asset catalog into the generated projects.

Colors come from the Mac icon: its inner panel runs from a warm near-black at
the top left to a deeper one at the bottom right, and the mark is warm white.

Run after the brand mark changes:  python3 scripts/make-mobile-icons.py
Requires Pillow, resvg (brew install resvg) and the Tauri CLI.
"""
import json
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

REPO_ROOT = Path(__file__).resolve().parent.parent
MARK_SVG = REPO_ROOT / "branding/Reverie Logo Update.svg"
OUT_DIR = REPO_ROOT / "branding/mobile"
MOBILE_APP = REPO_ROOT / "apps/mobile"

SIZE = 1024
PANEL_TOP_LEFT = (31, 29, 27)
PANEL_BOTTOM_RIGHT = (12, 11, 10)
MARK_COLOR = (244, 241, 238)

# Mark height as a share of the canvas. The adaptive foreground is smaller
# because launchers crop the outer third of the 108 dp layer.
IOS_MARK_HEIGHT = 0.50
ANDROID_MARK_HEIGHT = 0.40


def panel_gradient() -> Image.Image:
    """Diagonal gradient matching the Mac icon's inner panel."""
    span = 2 * (SIZE - 1)
    ramp = Image.new("L", (SIZE, SIZE))
    ramp.putdata([round(255 * (x + y) / span) for y in range(SIZE) for x in range(SIZE)])
    start = Image.new("RGB", (SIZE, SIZE), PANEL_TOP_LEFT)
    end = Image.new("RGB", (SIZE, SIZE), PANEL_BOTTOM_RIGHT)
    return Image.composite(end, start, ramp).convert("RGBA")


def render_mark(height_share: float, color: tuple[int, int, int]) -> Image.Image:
    """The mark, centered on a transparent square canvas."""
    with tempfile.TemporaryDirectory() as tmp:
        svg = MARK_SVG.read_text().replace('fill="black"', 'fill="#{:02x}{:02x}{:02x}"'.format(*color))
        src = Path(tmp) / "mark.svg"
        out = Path(tmp) / "mark.png"
        src.write_text(svg)
        # Render large, then crop to the artwork and scale into place.
        subprocess.run(["resvg", "-w", "2048", str(src), str(out)], check=True)
        mark = Image.open(out).convert("RGBA")
    mark = mark.crop(mark.getbbox())
    target_h = round(SIZE * height_share)
    target_w = round(mark.width * target_h / mark.height)
    mark = mark.resize((target_w, target_h), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    canvas.alpha_composite(mark, ((SIZE - target_w) // 2, (SIZE - target_h) // 2))
    return canvas


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    background = panel_gradient()

    ios = background.copy()
    ios.alpha_composite(render_mark(IOS_MARK_HEIGHT, MARK_COLOR))
    ios.convert("RGB").save(OUT_DIR / "ios.png")

    background.convert("RGB").save(OUT_DIR / "android-background.png")
    render_mark(ANDROID_MARK_HEIGHT, MARK_COLOR).save(OUT_DIR / "android-foreground.png")
    render_mark(ANDROID_MARK_HEIGHT, (255, 255, 255)).save(OUT_DIR / "android-monochrome.png")

    manifest = {
        "default": "ios.png",
        "bg_color": "#{:02x}{:02x}{:02x}".format(*PANEL_BOTTOM_RIGHT),
        "android_bg": "android-background.png",
        "android_fg": "android-foreground.png",
        "android_fg_scale": 100,
        "android_monochrome": "android-monochrome.png",
    }
    (OUT_DIR / "icon.json").write_text(json.dumps(manifest, indent=2) + "\n")

    subprocess.run(
        ["npm", "run", "tauri", "--", "icon", str(OUT_DIR / "icon.json")],
        cwd=MOBILE_APP,
        check=True,
    )


if __name__ == "__main__":
    main()

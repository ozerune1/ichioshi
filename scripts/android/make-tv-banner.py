#!/usr/bin/env python3
"""The Android TV banner (320x180, the xhdpi size of the 160x90dp banner TV
launchers show): the app's icon and its name on the app's bar colour.

Run from the repository's root after the icon changes:
    python3 scripts/android/make-tv-banner.py
(Needs Pillow; the icon PNGs come from scripts/make-icons.sh.)
"""
from PIL import Image, ImageDraw, ImageFont

W, H = 320, 180
BARS = (0x11, 0x14, 0x1B, 255)
OUT = "mobile/src-tauri/gen/android/app/src/main/res/drawable-xhdpi/tv_banner.png"

banner = Image.new("RGBA", (W, H), BARS)
icon = Image.open("assets/icon/png/ichioshi-256.png").convert("RGBA").resize((104, 104), Image.LANCZOS)
font = ImageFont.truetype("mobile/public/fonts/Inter-Bold.ttf", 40)
draw = ImageDraw.Draw(banner)
name = "Ichioshi"
left, top, right, bottom = draw.textbbox((0, 0), name, font=font)
gap = 16
total = icon.width + gap + (right - left)
x = (W - total) // 2
banner.alpha_composite(icon, (x, (H - icon.height) // 2))
draw.text((x + icon.width + gap - left, (H - (bottom - top)) // 2 - top), name, font=font, fill=(0xE9, 0xEC, 0xF3, 255))
banner.convert("RGB").save(OUT, optimize=True)
print(OUT)

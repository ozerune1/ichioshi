#!/usr/bin/env python3
"""The themes' fonts, from Google Fonts: assets/fonts/themes (the desktop
app's, TTF) and mobile/public/fonts/themes (the phone app's, WOFF2), with
their licences. Kept in the repository; run again only to change them.

    pip install fonttools brotli
    scripts/theme-fonts.py

Each is cut down to Latin letters (a Japanese font is megabytes; titles in
other scripts are drawn with the system's fonts, as they are in Inter), and
each weight says it's of its family. The fonts whose licence reserves their
name are left exactly as they came.
"""
import os
import re
import subprocess
from concurrent.futures import ProcessPoolExecutor

# Family: its folder in github.com/google/fonts, its weights.
FONTS = {
    "Figtree": ("ofl/figtree", [400, 500, 600, 700]),
    "Jost": ("ofl/jost", [400, 500, 600]),
    "Playfair Display": ("ofl/playfairdisplay", [700]),
    "Archivo": ("ofl/archivo", [400, 500, 600, 800]),
    "Archivo Narrow": ("ofl/archivonarrow", [500, 600, 700]),
    "Hanken Grotesk": ("ofl/hankengrotesk", [200, 300, 400, 500]),
    "Quicksand": ("ofl/quicksand", [500, 600, 700]),
    "Tilt Neon": ("ofl/tiltneon", [400]),
    "JetBrains Mono": ("ofl/jetbrainsmono", [400, 500, 700]),
    "Zen Kaku Gothic New": ("ofl/zenkakugothicnew", [400, 500, 700, 900]),
    "Shippori Mincho": ("ofl/shipporimincho", [600, 800]),
    "Dela Gothic One": ("ofl/delagothicone", [400]),
    "Chakra Petch": ("ofl/chakrapetch", [400, 500, 600, 700]),
    "DotGothic16": ("ofl/dotgothic16", [400]),
    "Pixelify Sans": ("ofl/pixelifysans", [600]),
    "Outfit": ("ofl/outfit", [300, 400, 500, 600]),
    "Alegreya Sans": ("ofl/alegreyasans", [400, 500, 700]),
    "Cormorant Garamond": ("ofl/cormorantgaramond", [600, 700]),
    "Saira": ("ofl/saira", [400, 500, 600]),
    "Doto": ("ofl/doto", [900]),
    "VT323": ("ofl/vt323", [400]),
    "Permanent Marker": ("apache/permanentmarker", [400]),
    "Baloo 2": ("ofl/baloo2", [500, 600, 700, 800]),
    "Anton": ("ofl/anton", [400]),
    "Instrument Sans": ("ofl/instrumentsans", [400, 500, 600]),
    "Instrument Serif": ("ofl/instrumentserif", [400]),
    "M PLUS Rounded 1c": ("ofl/roundedmplus1c", [500, 700, 800]),
    "Zen Maru Gothic": ("ofl/zenmarugothic", [500, 700]),
    "Kaisei Decol": ("ofl/kaiseidecol", [700]),
    "Yuji Syuku": ("ofl/yujisyuku", [400]),
}
# Their licence reserves their name: not changed.
RESERVED = {"Playfair Display", "Quicksand"}
STYLES = {200: "ExtraLight", 300: "Light", 400: "Regular", 500: "Medium",
          600: "SemiBold", 700: "Bold", 800: "ExtraBold", 900: "Black"}
LETTERS = [
    *range(0x20, 0x7F), *range(0xA0, 0x250), *range(0x2BB, 0x2DE), 0x1E9E,
    *range(0x1EA0, 0x1EFA), *range(0x2010, 0x2028), *range(0x2030, 0x203B),
    0x2044, 0x20AC, 0x2122, 0x2190, 0x2191, 0x2192, 0x2193, 0x2212,
]
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
TTF = os.path.join(ROOT, "assets/fonts/themes")
WOFF2 = os.path.join(ROOT, "mobile/public/fonts/themes")


def get(url):
    # (Google gives an old browser whole TTFs.)
    out = subprocess.run(["curl", "-fsSL", "--retry", "3", "-A", "Wget/1.0", url],
                         check=True, capture_output=True)
    return out.stdout


def font(job):
    from fontTools import subset
    from fontTools.ttLib import TTFont
    family, weight, single = job
    query = family.replace(" ", "+") + ("" if single else f":wght@{weight}")
    css = get(f"https://fonts.googleapis.com/css2?family={query}").decode()
    data = get(re.search(r"url\((https://[^)]+\.ttf)\)", css)[1])
    name = f"{family.replace(' ', '')}-{weight}"
    file = os.path.join(TTF, name + ".ttf")
    with open(file, "wb") as f:
        f.write(data)
    if family not in RESERVED:
        options = subset.Options()
        options.layout_features = ["kern", "liga", "calt", "ccmp", "locl", "mark", "mkmk"]
        options.name_IDs = ["*"]
        options.hinting = False
        options.notdef_outline = True
        options.drop_tables += ["vhea", "vmtx", "VORG", "DSIG"]
        t = TTFont(file)
        s = subset.Subsetter(options)
        s.populate(unicodes=LETTERS)
        s.subset(t)
        for i, value in ((1, family), (2, STYLES[weight]), (16, family), (17, STYLES[weight])):
            t["name"].setName(value, i, 3, 1, 0x409)
        t["OS/2"].usWeightClass = weight
        t.save(file)
    t = TTFont(file)
    t.flavor = "woff2"
    t.save(os.path.join(WOFF2, name + ".woff2"))
    return name


def main():
    for d in (TTF, WOFF2):
        os.makedirs(d, exist_ok=True)
        for old in os.listdir(d):
            os.remove(os.path.join(d, old))
    jobs = [(f, w, ws == [400]) for f, (_, ws) in FONTS.items() for w in ws]
    with ProcessPoolExecutor(4) as pool:
        print(len(list(pool.map(font, jobs))), "fonts")
    # The licences: one copy of the text they share, and each one's notice.
    notices, text = [], ""
    for family, (folder, _) in FONTS.items():
        if folder.startswith("apache/"):
            lic = get(f"https://raw.githubusercontent.com/google/fonts/main/{folder}/LICENSE.txt")
            with open(os.path.join(TTF, "PermanentMarker-LICENSE.txt"), "wb") as f:
                f.write(lic)
            continue
        raw = get(f"https://raw.githubusercontent.com/google/fonts/main/{folder}/OFL.txt")
        lic = raw.decode("utf-8-sig").replace("\r\n", "\n")
        notice, _, body = lic.partition("This Font Software is licensed under")
        notices.append(f"{family}: " + " ".join(notice.split()))
        text = text or "This Font Software is licensed under" + body
    with open(os.path.join(TTF, "OFL.txt"), "w") as f:
        f.write("\n".join(notices) + "\n\n" + text.strip() + "\n")
    for n in ("OFL.txt", "PermanentMarker-LICENSE.txt"):
        with open(os.path.join(TTF, n)) as a, open(os.path.join(WOFF2, n), "w") as b:
            b.write(a.read())


if __name__ == "__main__":
    main()

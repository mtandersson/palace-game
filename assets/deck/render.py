#!/usr/bin/env python3
"""Regenerate the two embedded Palace atlases from the local CC0 SVG originals."""
from hashlib import sha256
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import xml.etree.ElementTree as ET
from zipfile import ZipFile

from PIL import Image

ROOT = Path(__file__).resolve().parent
SVG = "{http://www.w3.org/2000/svg}"
LINK = "{http://www.w3.org/1999/xlink}href"
ET.register_namespace("", SVG[1:-1])
ET.register_namespace("xlink", LINK[1:-5])
FACES = [r + s for s in "SHCD" for r in "23456789TJQKA"] + ["1B"]
PALETTE = {"black": "#101d2a", "red": "#c01630", "#44F": "#154a77", "#FC4": "#f8bc38"}


def back(card):
    # The original small lattice aliases badly at 60 px. Use a larger repeat,
    # inset double rules and a two-way Palace emblem in the same colourway.
    pattern = card.find(f".//{SVG}pattern")
    pattern.set("patternTransform", "scale(4)")
    pattern[0].set("fill", "#275b69")
    card.insert(1, ET.fromstring('<rect x="-108" y="-156" width="216" height="312" rx="12" fill="#163751"/>'))
    card.append(ET.fromstring("""
    <g fill="#163751" stroke="#fbd489" stroke-width="2.5">
      <rect x="-101" y="-149" width="202" height="298" rx="9" fill="none"/>
      <rect x="-94" y="-142" width="188" height="284" rx="5" stroke-width="1" fill="none"/>
      <path d="M0 -92L75 0L0 92L-75 0Z"/>
      <path d="M0 -81L66 0L0 81L-66 0Z" stroke-width="1"/>
      <g fill="#fbd489" stroke="none">
        <path d="M-39 -34L-13 -21L0 -49L13 -21L39 -34L30 -10H-30Z"/>
        <path d="M-39 34L-13 21L0 49L13 21L39 34L30 10H-30Z"/>
        <path d="M-32 -4H32V4H-32Z"/>
      </g>
    </g>"""))


def face(card, name):
    # Keep the original SVG glyphs; provide a jumbo corner and a narrower
    # centre field. Even a 50-card fan exposes ~13 units on the board.
    field = ET.SubElement(card, "g", transform="scale(.815 .985)")
    for node in list(card)[1:-1]:
        card.remove(node)
        if name == "AS":  # replace the print-only QR and text with the pip
            continue
        for child in list(node):
            if child.get("width") in ("32", "26.769"):
                node.remove(child)
        if node.get("width") not in ("32", "26.769"):
            field.append(node)
    suit = name[::-1]
    if name == "AS":
        ET.SubElement(field, "use", {LINK: "#SSA", "width": "154", "height": "154",
                                      "x": "-77", "y": "-77", "fill": "black"})
    elif name.startswith("A"):
        field[0].attrib.update(width="132", height="132", x="-66", y="-66")
    for rotation in ("0", "180"):
        corner = ET.SubElement(card, "g", transform=f"rotate({rotation}) translate(-95 0)")
        ET.SubElement(corner, "use", {LINK: "#V" + suit, "width": "57", "height": "57",
                                      "x": "-28.5", "y": "-155"})
        ET.SubElement(corner, "use", {LINK: "#S" + suit, "width": "43", "height": "43",
                                      "x": "-21.5", "y": "-91", "fill": "black"})
    for glyph in card.iter():
        if glyph.get("stroke-width") == "80":
            glyph.set("stroke-width", "106")
        for key in ("stroke", "fill"):
            if glyph.get(key) in PALETTE:
                glyph.set(key, PALETTE[glyph.get(key)])


def sheet():
    root = ET.Element(SVG + "svg", width="1920", height="2352", viewBox="0 0 1920 2352")
    with ZipFile(ROOT / "originals.zip") as archive:
        for i, name in enumerate(FACES):
            src = name[1] + "-" + name[0].replace("T", "10") + ".svg"
            card = ET.fromstring(archive.read(src))
            assert card.get("face") == name, src
            card.remove(card.find(SVG + "rect"))  # use Palace's existing border
            if name == "1B":
                back(card)
            else:
                face(card, name)
            group = ET.SubElement(root, "g", transform=f"translate({120 + 240*(i%8)} {168 + 336*(i//8)})")
            group.extend(card)
    return ET.tostring(root, encoding="utf-8")


def main():
    with TemporaryDirectory() as work:
        source, rendered = Path(work) / "sheet.svg", Path(work) / "sheet.png"
        source.write_bytes(sheet())
        subprocess.run(["inkscape", str(source), "--export-width=3840", "--export-filename=" + str(rendered)], check=True)
        with Image.open(rendered) as image:
            assert image.size == (3840, 4704)
            for w in (70, 200):
                h = w * 7 // 5
                atlas = Image.new("RGBA", (8*(w+4), 7*(h+4)))
                for i in range(len(FACES)):
                    x, y = i%8, i//8
                    card = image.crop((480*x, 672*y, 480*(x+1), 672*(y+1)))
                    tile = card.resize((w, h), Image.Resampling.LANCZOS)
                    atlas.paste(tile, ((w+4)*x + 2, (h+4)*y + 2))
                path = ROOT / f"cards-{w}.png"
                atlas.save(path, optimize=True)
                print(sha256(path.read_bytes()).hexdigest(), path.name)


if __name__ == "__main__":
    main()

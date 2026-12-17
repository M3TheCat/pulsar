"""Zeichnet das Pulsar-Logo: ein schwarzer Stern (Punkt) mit einer schraegen Achse,
um die er rotiert, auf einer weissen, abgerundeten Kachel.

Schreibt:
  pulsar.png        256x256, fuer README
  pulsar.ico        Exe-Icon (16 bis 256 px)
  pulsar.rgba       64x64 RGBA, Fenster-Icon
  pulsar_mark.rgba  128x128 RGBA, Logo in der App

Aufruf:  python assets/make_icon.py
"""
import math
import struct
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).parent

TILE = (255, 255, 255)   # Kachel weiss
INK = (0, 0, 0)          # Zeichen schwarz
RADIUS = 0.22            # Eckenradius der Kachel (relativ zur Groesse)

# Alle Masse relativ zur Kachelgroesse
CORE = 0.15              # Radius des Sterns (Punkt in der Mitte)
AXIS = 0.37              # halbe Laenge der Achse
AXIS_W0 = 0.055          # Strichstaerke der Achse am Stern
AXIS_W1 = 0.105          # Strichstaerke am aeusseren Ende (Strahl wird nach aussen breiter, runde Enden)
ANGLE = 45               # Neigung der Achse (0 = senkrecht)


def render(size):
    ss = 8
    big = size * ss
    tile = Image.new("L", (big, big), 0)
    ImageDraw.Draw(tile).rounded_rectangle([0, 0, big - 1, big - 1], radius=RADIUS * big, fill=255)
    mark = Image.new("L", (big, big), 0)
    d = ImageDraw.Draw(mark)
    c = big / 2
    a = math.radians(ANGLE)
    ux, uy = math.sin(a), -math.cos(a)   # Richtung der Achse
    nx, ny = -uy, ux                     # quer dazu
    h0, h1 = AXIS_W0 * big / 2, AXIS_W1 * big / 2
    for sgn in (1, -1):
        ex, ey = c + sgn * ux * AXIS * big, c + sgn * uy * AXIS * big
        # Strahl: schmal am Stern, nach aussen breiter
        d.polygon([(c + nx * h0, c + ny * h0), (ex + nx * h1, ey + ny * h1),
                   (ex - nx * h1, ey - ny * h1), (c - nx * h0, c - ny * h0)], fill=255)
        d.ellipse([ex - h1, ey - h1, ex + h1, ey + h1], fill=255)
    r = CORE * big
    d.ellipse([c - r, c - r, c + r, c + r], fill=255)
    img = Image.new("RGBA", (big, big), TILE + (0,))
    img.paste(INK + (255,), (0, 0), mark)
    img.putalpha(tile)
    return img.resize((size, size), Image.LANCZOS)


def main():
    sizes = [16, 24, 32, 48, 64, 128, 256]
    imgs = {s: render(s) for s in sizes}
    imgs[256].save(OUT / "pulsar.png")
    (OUT / "pulsar.rgba").write_bytes(imgs[64].tobytes())
    (OUT / "pulsar_mark.rgba").write_bytes(render(128).tobytes())

    pngs = []
    for s in sizes:
        buf = BytesIO()
        imgs[s].save(buf, "PNG")
        pngs.append(buf.getvalue())
    ico = struct.pack("<HHH", 0, 1, len(sizes))
    off = 6 + 16 * len(sizes)
    for s, p in zip(sizes, pngs):
        dim = 0 if s >= 256 else s
        ico += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(p), off)
        off += len(p)
    ico += b"".join(pngs)
    (OUT / "pulsar.ico").write_bytes(ico)
    print("ok")


if __name__ == "__main__":
    main()

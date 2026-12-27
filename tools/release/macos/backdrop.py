"""Offline, font-free DMG artwork. Coordinates are Finder points at 1x."""
from hashlib import sha256
import json
from math import cos, sin, pi, hypot, ceil
from pathlib import Path
import struct
import tempfile
import zlib


WIDTH, HEIGHT = 720, 440
LEFT, RIGHT, Y = 172, 548, 244
NAME = "triai-install.png"
GOLD = (246, 186, 74)
LIGHT = (255, 229, 161)
NIGHT = (14, 26, 48)


def layout():
    config = json.loads(Path(__file__).with_name("bundle.json").read_bytes())["macOS"]["dmg"]
    if config != {
        "background": "generated/" + NAME,
        "windowSize": {"width": WIDTH, "height": HEIGHT},
        "appPosition": {"x": LEFT, "y": Y},
        "applicationFolderPosition": {"x": RIGHT, "y": Y},
    }:
        raise ValueError("DMG icon placement no longer matches its artwork")
    return config


def draw():
    # Paint flat vector shapes on a 2x grid, then resolve four samples per
    # pixel. No system fonts, rendering engines, clock or external assets.
    w = WIDTH * 2
    rows = []
    for y in range(HEIGHT):
        row = bytearray()
        for x in range(WIDTH):
            r = max(0, 1 - hypot(x - 360, y - 103) / 345) ** 2
            b = max(0, 1 - hypot(abs(x - 360) - 188, y - Y) / 193) ** 2
            shade = y / HEIGHT
            rgb = bytes((int(14 + 33*r + 21*b - 5*shade),
                         int(26 + 37*r + 43*b - 7*shade),
                         int(48 + 43*r + 56*b - 9*shade)))
            row.extend(rgb * 2)
        rows.extend([row, row.copy()])

    def fill(points, color):
        edges = []
        for (x, y), (u, v) in zip(points, points[1:] + points[:1]):
            if y != v:
                edges.append((min(y, v), max(y, v), x, y, (u-x)/(v-y)))
        for line in range(max(0, int(min(p[1] for p in points)*2)),
                          min(len(rows), ceil(max(p[1] for p in points)*2))):
            h = (line + .5) / 2
            cuts = sorted(ceil((x + (h-y)*s)*2 - .5)
                          for lo, hi, x, y, s in edges if lo <= h < hi)
            for start, end in zip(cuts[::2], cuts[1::2]):
                a, b = max(0, start), min(w, end)
                if b > a:
                    rows[line][3*a:3*b] = bytes(color) * (b-a)

    def arc(x, y, rx, ry, start=0, end=360):
        n = max(16, int(max(rx, ry) * abs(end-start) / 180))
        angles = ((start + (end-start)*i/n)*pi/180 for i in range(n+1))
        return [(x + rx*cos(t), y + ry*sin(t)) for t in angles]

    def circle(x, y, r, ink):
        fill(arc(x, y, r, r), ink)

    def line(points, ink, width=1):
        for (x, y), (u, v) in zip(points, points[1:]):
            d = hypot(u-x, v-y)
            if d:
                a, b = (v-y)*width/(2*d), (x-u)*width/(2*d)
                fill([(x+a,y+b), (u+a,v+b), (u-a,v-b), (x-a,y-b)], ink)

    def star(x, y, size, ink):
        fill([(x+size*a, y+1.4*size*b) for a,b in
              [(0,-1),(.22,-.2),(1,0),(.22,.2),(0,1),(-.22,.2),(-1,0),(-.22,-.2)]], ink)

    # A celestial map around the three oracles. Leave the two live Finder
    # icons and their localized captions free of drawn labels or imitations.
    for side in [-1, 1]:
        nodes = [(360+side*x,y) for x,y in [(323,115),(245,65),(168,87),(123,50),(65,74)]]
        line(nodes, (65, 79, 97))
        for i,(x,y) in enumerate(nodes):
            star(x, y, (2,5,2,3,1.5)[i], LIGHT)
        for x,y in [(47,37),(197,44),(289,98),(146,121),(309,175),(278,42),(315,323)]:
            circle(360+side*x, y, 1, (150,164,181))
        cx = 360+188*side
        for radius, ink in [(91,(73,94,112)),(97,(48,69,92))]:
            line(arc(cx,Y,radius,radius,122,418), ink)
        star(cx, Y-94, 4, GOLD)

    # Honey moon, a frontal figure and two mirrored profiles in layered veils.
    line(arc(360,102,75,75,187,353), (174,137,86))
    circle(360,102,63, GOLD)
    circle(360,102,59, LIGHT)
    circle(360,82,21, NIGHT)
    fill([(340,80),(380,80),(395,146),(325,146)], NIGHT)
    fill(arc(360,86,12,16), (219,143,70))
    fill([(346,82),(360,68),(374,82),(360,76)], NIGHT)
    line([(343,73),(353,69),(360,62),(367,69),(377,73)], GOLD, 1.5)
    star(360,53,4,NIGHT)
    for side in [-1,1]:
        def reflect(points):
            return [(360+side*x,y) for x,y in points]
        circle(360+side*42,109,22,NIGHT)
        fill(reflect([(20,111),(62,99),(83,145),(66,144),(40,157),(17,134)]),NIGHT)
        fill(reflect([(44,97),(31,101),(29,109),(24,114),(28,115),(29,122),(37,123),
                      (42,132),(49,131),(45,115),(49,105)]), (236,165,86))
        line(reflect([(28,96),(38,92),(50,94),(58,102),(60,113),(72,133)]),GOLD,1.6)
        line(reflect([(48,100),(54,106),(55,119),(63,132)]), (155,120,83))
        line(reflect([(75,145),(56,141),(42,137),(27,127),(14,129),(8,134)]),LIGHT,2)
        line(reflect([(38,146),(19,148),(9,145)]), (163,134,85))
        star(360+side*47,93,3,LIGHT)
    fill([(360,106),(368,125),(352,125)],GOLD)
    circle(360,125,8,GOLD)
    circle(357,126,2,LIGHT)
    line(arc(360,101,70,70,53,127), (203,161,89))
    star(360,171,5,LIGHT)

    # One visual verb: drag from left to right.
    line([(296,Y),(422,Y)],GOLD,3)
    line([(402,Y-17),(423,Y),(402,Y+17)],LIGHT,3.5)
    circle(296,Y,4,GOLD)
    for i in range(3):
        circle(320+i*12,Y,2,LIGHT)
    for h in range(3):
        line(arc(360,303+h*8,377,85,22,158), (47,65,87))
    star(360,396,5,GOLD)
    scanlines = bytearray()
    for a,b in zip(rows[::2],rows[1::2]):
        scanlines.append(0)
        for i in range(0,len(a),6):
            for k in range(i,i+3):
                scanlines.append((a[k]+a[k+3]+b[k]+b[k+3]+2)//4)
    return scanlines


def png():
    def chunk(kind, payload):
        return (struct.pack(">I", len(payload)) + kind + payload
                + struct.pack(">I", zlib.crc32(kind + payload)))
    header = struct.pack(">IIBBBBB", WIDTH, HEIGHT, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"sRGB", b"\0") + chunk(b"IDAT", zlib.compress(draw(), 9)) + chunk(b"IEND", b""))


def generate(output):
    layout()
    output = Path(output)
    if output.name != NAME or output.parent.name != "generated" or output.parent.is_symlink():
        raise ValueError("unexpected DMG background destination")
    output.parent.mkdir(exist_ok=True)
    data = png()
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        candidate = Path(tmp) / NAME
        candidate.write_bytes(data)
        candidate.chmod(0o644)
        candidate.replace(output)
    return sha256(data).hexdigest()

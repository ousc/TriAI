"""Render the nine engraving layers of assets/triai.svg to the MUI2 sidebar."""
from math import ceil, hypot
from pathlib import Path
import re
import struct
from xml.etree import ElementTree

WIDTH, HEIGHT, SCALE = 164, 314, 4
W, H = WIDTH * SCALE, HEIGHT * SCALE
ART = Path(__file__).resolve().parents[3] / "assets/triai.svg"


def contours(path):
    # This plate contains only absolute moves and relative lines/cubics.
    # Reject new syntax rather than silently dropping part of a figure.
    if not re.fullmatch(r"[Mclz0-9 \-]+", path):
        raise ValueError("unsupported engraving command")
    points = []
    for command, args in re.findall(r"([Mclz])([^Mclz]*)", path):
        numbers = list(map(int, re.findall(r"-?[0-9]+", args)))
        if command == "M":
            if points:
                raise ValueError("open engraving contour")
            x, y = numbers
            points.append((x, y))
        elif command == "z":
            yield points + [points[0]]
            points = []
        elif command == "l":
            for i in range(0, len(numbers), 2):
                x, y = x + numbers[i], y + numbers[i+1]
                points.append((x, y))
        elif command == "c":
            for i in range(0, len(numbers), 6):
                a, b, c, d, dx, dy = numbers[i:i+6]
                for t in (0.25, 0.5, 0.75, 1):
                    u = 1 - t
                    points.append((x + 3*u*u*t*a + 3*u*t*t*c + t**3*dx,
                                   y + 3*u*u*t*b + 3*u*t*t*d + t**3*dy))
                x, y = x + dx, y + dy
    if points:
        raise ValueError("open engraving contour")


def layer(pixels, path, color):
    # Frame the sisters around the drop at (1226, 530). Preserve the source
    # aspect ratio and use the SVG non-zero winding rule for overlapping paths.
    rows = [[] for _ in range(H)]
    scale = W / 1024
    for points in contours(path):
        points = [((x - 648)*scale, y*scale + 74*SCALE) for x, y in points]
        for (x, y), (xx, yy) in zip(points, points[1:]):
            start = max(0, ceil(min(y, yy) - 0.5))
            end = min(H, ceil(max(y, yy) - 0.5))
            for row in range(start, end):
                col = x + (row + 0.5 - y)*(xx - x)/(yy - y)
                rows[row].append((ceil(col - 0.5), 1 if yy > y else -1))
    for y, spans in enumerate(rows):
        winding = 0
        for x, direction in sorted(spans):
            if not winding:
                left = max(0, x)
            winding += direction
            if not winding and left < min(W, x):
                pixels[y][left:min(W, x)] = [color] * (min(W, x) - left)
        if winding:
            raise ValueError("unclosed engraving scanline")


def sidebar(destination):
    root = ElementTree.parse(ART).getroot()
    layers = root.findall("{*}g[@id='thriai']/{*}path")
    if root.get("viewBox") != "0 0 1672 941" or len(layers) != 9:
        raise ValueError("unexpected triAI engraving")
    night, gold = (7, 15, 36), (255, 223, 151)
    pixels = [[night] * W for _ in range(H)]
    for node in layers:
        layer(pixels, node.attrib["d"], tuple(bytes.fromhex(node.attrib["fill"][1:])))
    # A narrow constellation above and below the engraving.
    for x, y, radius in [(82, 36, 7), (40, 56, 2), (134, 41, 2.5), (22, 87, 1.5),
                         (82, 274, 5), (67, 274, 1.5), (97, 274, 1.5)]:
        for j in range(int((y-radius)*SCALE), int((y+radius)*SCALE)):
            for i in range(int((x-radius)*SCALE), int((x+radius)*SCALE)):
                if (abs(i/SCALE-x)**0.5 + abs(j/SCALE-y)**0.5)**2 < radius:
                    pixels[j][i] = gold
    # 24-bit bottom-up BGR. The 164-pixel rows need no DWORD padding.
    data = bytearray()
    for y in reversed(range(HEIGHT)):
        for x in range(WIDTH):
            block = [p for row in pixels[y*SCALE:(y+1)*SCALE] for p in row[x*SCALE:(x+1)*SCALE]]
            fade = min(1, max(0, (224-y)/22), max(0, (y-74)/12)) if y <= 225 and y >= 74 else 1
            glow = max(0, 1 - hypot(x-92, y-158)/25)**2
            for k in (2, 1, 0):
                base = sum(p[k] for p in block) / len(block)
                value = night[k] + (base-night[k])*fade + (140, 72, 4)[k]*glow
                data.append(min(255, round(value)))
    header = struct.pack("<2sIHHI", b"BM", 54+len(data), 0, 0, 54)
    info = struct.pack("<IiiHHIIiiII", 40, WIDTH, HEIGHT, 1, 24, 0, len(data), 3780, 3780, 0, 0)
    with destination.open("xb") as out:
        out.write(header + info + data)

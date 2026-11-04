"""Render a generated MapSpec with the game's tile assets.

Usage:
    cargo run --release -- search-maps --iters 20000 --seed 1 --out /tmp/elites.json
    python3 tools/render_map.py /tmp/elites.json 6 docs/maps/generated.png

Reads `MapSpec` JSON (or MAP-Elites / map-report JSON that wraps one in `map`).
"""
import json
import sys

from PIL import Image, ImageDraw

M = 18          # margin
HEAD = 46       # title band
FOOT = 34       # legend band

LAND = (216, 196, 138, 255)
LAND_LINE = (196, 175, 118, 255)
WATER = (59, 116, 168, 255)
WATER_HI = (82, 145, 196, 255)
INK = (245, 240, 228, 255)
BG = (43, 43, 43, 255)


def sprite(sheet, index, w=12):
    return sheet.crop((w * index, 0, w * index + w, 13))


def bit(bd, x, y):
    return (bd >> (x * 16 + y)) & 1


def render_spec(spec, S=48, legend=True, title=None):
    """Draw one map. `title` overrides the automatic caption."""
    w, h = spec["width"], spec["height"]
    river = int(spec["river"], 16)
    temples = int(spec["temples"], 16)

    sheet = Image.open("assets/tiles.png").convert("RGBA")
    temple_img = sprite(sheet, 11).resize((S, S), Image.NEAREST)

    W = M * 2 + w * S
    H = HEAD + M * 2 + h * S + (FOOT if legend else 0)
    img = Image.new("RGBA", (W, H), BG)
    d = ImageDraw.Draw(img)

    for x in range(h):
        for y in range(w):
            px = M + y * S
            py = HEAD + M + x * S
            d.rectangle([px, py, px + S - 1, py + S - 1], fill=LAND, outline=LAND_LINE)

    for x in range(h):
        for y in range(w):
            if not bit(river, x, y):
                continue
            px = M + y * S
            py = HEAD + M + x * S
            d.rectangle([px, py, px + S - 1, py + S - 1], fill=WATER, outline=(45, 92, 135, 255))
            d.line([px + 6, py + S // 2, px + S - 6, py + S // 2], fill=WATER_HI, width=3)

    slots = set()
    for x in range(h):
        for y in range(w):
            if not bit(temples, x, y):
                continue
            for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
                if 0 <= nx < h and 0 <= ny < w:
                    if not bit(river, nx, ny) and not bit(temples, nx, ny):
                        slots.add((nx, ny))
    for (x, y) in slots:
        cx = M + y * S + S // 2
        cy = HEAD + M + x * S + S // 2
        r = max(4, S // 5)
        d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=(150, 132, 92, 255), width=2)

    n_temples = 0
    for x in range(h):
        for y in range(w):
            if bit(temples, x, y):
                n_temples += 1
                img.alpha_composite(temple_img, (M + y * S, HEAD + M + x * S))

    if title is None:
        title = f"{spec['name']}   {w}x{h}   temples {n_temples}   slots {len(slots)}"
    d.text((M, 14), title, fill=INK)

    if legend:
        ly = H - FOOT + 8
        d.rectangle([M, ly, M + 22, ly + 22], fill=WATER)
        d.text((M + 30, ly + 3), "river", fill=INK)
        img.alpha_composite(temple_img.resize((22, 22), Image.NEAREST), (M + 90, ly))
        d.text((M + 118, ly + 3), "temple + treasure", fill=INK)
        d.ellipse([M + 260, ly + 4, M + 278, ly + 22], outline=INK, width=2)
        d.text((M + 288, ly + 3), "leader slot", fill=INK)

    return img


def main():
    path = sys.argv[1] if len(sys.argv) > 1 else "/tmp/elites.json"
    index = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    out = sys.argv[3] if len(sys.argv) > 3 else "docs/maps/generated.png"

    entry = json.load(open(path))[index]
    spec = entry["map"]
    if "score" in entry:
        label, score = "static score", entry["score"]
    else:
        label, score = "total score", entry.get("metrics", {}).get("total_score", 0.0)

    img = render_spec(
        spec,
        title=f"{spec['name']}   {spec['width']}x{spec['height']}   {label} {score:.2f}",
    )
    img.save(out)
    print(out, img.size)


if __name__ == "__main__":
    main()

"""Contact sheet: the rulebook board first, then the measured winners.

Usage:
    python3 tools/render_portfolio.py \
        --default /tmp/fr_off.json \
        --winners /tmp/final_eval.json \
        --out docs/maps/portfolio.png
"""
import argparse
import json

from PIL import Image, ImageDraw

import render_map as rm

COLS = 3
S = 34
GAP = 16
CAPTION = 38
HEADER = 54
LEGEND = 40
INK = rm.INK
BG = rm.BG


def load_reports(path):
    return json.load(open(path))


def river_info(spec):
    w, h = spec["width"], spec["height"]
    bd = int(spec["river"], 16)
    cells = {(i // 16, i % 16) for i in range(176) if (bd >> i) & 1}
    seen = set()
    orients = []
    for start in cells:
        if start in seen:
            continue
        q = [start]
        seen.add(start)
        comp = []
        while q:
            p = q.pop()
            comp.append(p)
            x, y = p
            for n in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)):
                if n in cells and n not in seen:
                    seen.add(n)
                    q.append(n)
        xs = [p[0] for p in comp]
        ys = [p[1] for p in comp]
        orients.append("V" if max(xs) - min(xs) > max(ys) - min(ys) else "H")
    return len(orients), "".join(orients)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--default", required=True)
    ap.add_argument("--winners", required=True)
    ap.add_argument("--out", default="docs/maps/portfolio.png")
    ap.add_argument("--cols", type=int, default=COLS)
    args = ap.parse_args()

    entries = []
    for rep in load_reports(args.default):
        if rep["name"] == "default":
            entries.append(("rulebook", rep["map"], rep["metrics"]))
    for rep in load_reports(args.winners):
        entries.append((rep["name"], rep["map"], rep["metrics"]))

    panels = []
    for name, spec, metrics in entries:
        title = f"{name}  {spec['width']}x{spec['height']}"
        img = rm.render_spec(spec, S=S, legend=False, title=title)
        rivers, ori = river_info(spec)
        panels.append((img, f"{rivers} river{'s' if rivers != 1 else ''} ({ori})  "
                            f"total {metrics['total_score']:.2f}"))

    cols = args.cols
    rows = (len(panels) + cols - 1) // cols
    col_w = max(p[0].width for p in panels) + GAP
    row_h = max(p[0].height for p in panels) + CAPTION + GAP
    W = GAP + cols * col_w
    H = HEADER + rows * row_h + LEGEND
    out = Image.new("RGBA", (W, H), BG)
    d = ImageDraw.Draw(out)

    d.text((GAP, 18), "Land Between Rivers - 4p map portfolio", fill=INK)

    for i, (img, caption) in enumerate(panels):
        cx = GAP + (i % cols) * col_w
        cy = HEADER + (i // cols) * row_h
        out.alpha_composite(img, (cx, cy))
        d.text((cx + rm.M, cy + img.height - 14), caption, fill=INK)

    ly = H - LEGEND + 6
    d.rectangle([GAP, ly, GAP + 22, ly + 22], fill=rm.WATER)
    d.text((GAP + 30, ly + 3), "river", fill=INK)
    sheet = Image.open("assets/tiles.png").convert("RGBA")
    temple = rm.sprite(sheet, 11).resize((22, 22), Image.NEAREST)
    out.alpha_composite(temple, (GAP + 90, ly))
    d.text((GAP + 118, ly + 3), "temple + treasure", fill=INK)
    d.ellipse([GAP + 260, ly + 4, GAP + 278, ly + 22], outline=INK, width=2)
    d.text((GAP + 288, ly + 3), "leader slot", fill=INK)

    out.save(args.out)
    print(args.out, out.size)


if __name__ == "__main__":
    main()

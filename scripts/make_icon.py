"""Build the application icon (assets/icon.svg, assets/icon.ico) and the sidebar logo
(assets/forever.svg, the same mark without the tile).

The mark is the infinity-with-play of assets/forever.svg redrawn on a tile: one line of even
weight made of two circles joined by the two crossing diagonals, a real gap where one diagonal
passes over the other, and a play triangle in the right loop. Everything is flat. Sizes up to
32 px use a heavier line and no gap, so the loops stay open in the tray and on the taskbar.

Needs `resvg` on PATH (cargo install resvg) and Pillow.

    python scripts/make_icon.py [--style ring|disc] [--preview DIR]

ring: both loops are rings and the triangle sits inside the right one.
disc: the right loop is a filled disc with the triangle cut out of it.
"""

import argparse
import io
import math
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SMALL = 32

INK = "#f4f4f3"  # theme foreground
TILE_TOP, TILE_BOTTOM = "#1e1e21", "#0b0b0c"  # around the theme background #101011


def f(v: float) -> str:
    return f"{v:.2f}".rstrip("0").rstrip(".")


def infinity(cx: float, cy: float, lobe_gap: float, r: float) -> dict:
    """Centre line of an infinity sign: circles of radius `r` whose centres sit `lobe_gap`
    left and right of (cx, cy), joined by the two lines through (cx, cy) tangent to both."""
    left, right = cx - lobe_gap, cx + lobe_gap
    a = math.acos(r / lobe_gap)  # angle at a centre between the crossing and a tangent point
    dx, dy = r * math.cos(a), r * math.sin(a)
    lt, lb = (left + dx, cy - dy), (left + dx, cy + dy)
    rt, rb = (right - dx, cy - dy), (right - dx, cy + dy)
    p = lambda pt: f"{f(pt[0])} {f(pt[1])}"  # noqa: E731
    return {
        "loops": f"M{p(lt)}A{f(r)} {f(r)} 0 1 0 {p(lb)}M{p(rt)}A{f(r)} {f(r)} 0 1 1 {p(rb)}",
        "under": f"M{p(lb)}L{p(rt)}",
        "over": f"M{p(lt)}L{p(rb)}",
        "right": (right, cy),
    }


def play(cx: float, cy: float, h: float, corner: float) -> str:
    """Play triangle of height `h` with rounded corners, its centroid at (cx, cy)."""
    w = h * math.sqrt(3) / 2
    pts = [(cx - w / 3, cy - h / 2), (cx + 2 * w / 3, cy), (cx - w / 3, cy + h / 2)]
    out = []
    for i, (x, y) in enumerate(pts):
        prev, nxt = pts[i - 1], pts[(i + 1) % 3]

        def toward(a, b, d):
            length = math.hypot(b[0] - a[0], b[1] - a[1])
            return (a[0] + (b[0] - a[0]) * d / length, a[1] + (b[1] - a[1]) * d / length)

        start, end = toward((x, y), prev, corner), toward((x, y), nxt, corner)
        out.append(("L" if out else "M") + f"{f(start[0])} {f(start[1])}")
        out.append(f"Q{f(x)} {f(y)} {f(end[0])} {f(end[1])}")
    return "".join(out) + "Z"


def svg(style: str, small: bool, tile: bool = True) -> str:
    inset, radius = (0, 52) if small else (12, 56)
    stroke = 25 if small else 17
    r = 37 if small else 37
    lobe_gap = 48 if small else 48
    shape = infinity(128, 128, lobe_gap, r)
    rx, ry = shape["right"]
    gap = 0 if small else 6  # space on each side of the over diagonal

    if style == "disc":
        triangle = play(rx + 2, ry, 42 if small else 38, 4)
        right_fill = f'<circle cx="{f(rx)}" cy="{f(ry)}" r="{f(r)}" fill="{INK}"/>'
        cut = f'<path d="{triangle}" fill="black"/>'
        tri = ""
    else:
        triangle = play(rx + 2.5, ry, 30 if small else 32, 3.5)
        right_fill = ""
        cut = ""
        tri = f'<path d="{triangle}" fill="{INK}"/>'

    knock = (
        f'<path d="{shape["over"]}" stroke="black" stroke-width="{stroke + 2 * gap}" '
        'stroke-linecap="butt"/>'
        if gap
        else ""
    )
    if tile:
        header = '<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">'
        plate = (
            f'<rect x="{inset}" y="{inset}" width="{256 - 2 * inset}" height="{256 - 2 * inset}" '
            f'rx="{radius}" fill="url(#tile)"/>\n'
            f'  <rect x="{inset + 0.75}" y="{inset + 0.75}" width="{254.5 - 2 * inset}" '
            f'height="{254.5 - 2 * inset}" rx="{radius - 0.75}" fill="none" stroke="#ffffff" '
            'stroke-opacity="0.09" stroke-width="1.5"/>'
        )
    else:
        # The mark alone, cropped to its line with 1 unit to spare, for the window's sidebar.
        half_w = lobe_gap + r + stroke / 2 + 1
        half_h = r + stroke / 2 + 1
        x0, y0, w, h = 128 - half_w, 128 - half_h, 2 * half_w, 2 * half_h
        header = (
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{f(w)}" height="{f(h)}" '
            f'viewBox="{f(x0)} {f(y0)} {f(w)} {f(h)}">'
        )
        plate = ""
    return f"""{header}
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{TILE_TOP}"/>
      <stop offset="1" stop-color="{TILE_BOTTOM}"/>
    </linearGradient>
    <mask id="under" maskUnits="userSpaceOnUse" x="0" y="0" width="256" height="256">
      <rect width="256" height="256" fill="white"/>
      {knock}
    </mask>
    <mask id="over" maskUnits="userSpaceOnUse" x="0" y="0" width="256" height="256">
      <rect width="256" height="256" fill="white"/>
      {cut}
    </mask>
  </defs>
  {plate}
  <g fill="none" stroke="{INK}" stroke-width="{stroke}" stroke-linecap="round">
    <g mask="url(#under)">
      <path d="{shape["loops"]}"/>
      <path d="{shape["under"]}"/>
    </g>
    <g mask="url(#over)">
      <path d="{shape["over"]}"/>
      {right_fill}
    </g>
  </g>
  {tri}
</svg>
"""


def render(svg_text: str, size: int, resvg: str) -> bytes:
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp) / "icon.svg"
        out = Path(tmp) / "icon.png"
        src.write_text(svg_text, encoding="utf-8")
        subprocess.run(
            [resvg, "-w", str(size), "-h", str(size), str(src), str(out)], check=True
        )
        return out.read_bytes()


def main() -> int:
    from PIL import Image

    parser = argparse.ArgumentParser()
    parser.add_argument("--style", choices=["ring", "disc"], default="ring")
    parser.add_argument("--preview", type=Path, help="write PNGs here instead of assets/")
    args = parser.parse_args()

    resvg = shutil.which("resvg")
    if not resvg:
        print("resvg not found: cargo install resvg", file=sys.stderr)
        return 1

    large, small = svg(args.style, False), svg(args.style, True)
    images = [
        Image.open(io.BytesIO(render(small if s <= SMALL else large, s, resvg))).convert("RGBA")
        for s in SIZES
    ]

    if args.preview:
        args.preview.mkdir(parents=True, exist_ok=True)
        for size, im in zip(SIZES, images):
            im.save(args.preview / f"{args.style}-{size}.png")
        (args.preview / f"{args.style}.svg").write_text(large, encoding="utf-8")
        return 0

    (ROOT / "assets" / "icon.svg").write_text(large, encoding="utf-8")
    (ROOT / "assets" / "forever.svg").write_text(svg(args.style, False, tile=False), encoding="utf-8")
    images[-1].save(
        ROOT / "assets" / "icon.ico",
        format="ICO",
        sizes=[(s, s) for s in SIZES],
        append_images=images[:-1],
    )
    print(f"assets/icon.ico: {', '.join(map(str, SIZES))} px ({args.style})")
    return 0


if __name__ == "__main__":
    sys.exit(main())

"""Vectorises the emesene emoticons (24x24 pixel art) into SVG, once, for shipping.

    python tools/emesene_svg.py                  # every multizilla/themes/emesene/*.png -> .svg
    python tools/emesene_svg.py face-smile beer  # only these
    python tools/emesene_svg.py --sheet out.png  # also writes a contact sheet to compare

Needs (only for this tool, not for MultiZilla itself): vtracer, numpy, Pillow and wxPython.

How: the colours of the icon are reduced to a small palette (k-means), the image is enlarged
smoothly (bicubic, premultiplied alpha), every pixel snaps back to the nearest palette colour
and the alpha to fully on/off. That gives flat colour areas with round borders instead of
pixel staircases, which vtracer then traces into spline paths.
"""
import glob
import os
import re
import sys

import numpy as np
import vtracer
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EMESENE_DIR = os.path.join(ROOT, "multizilla", "themes", "emesene")
WORK = 384              # traced at this size (16x for 24 px)
COLOURS = 20            # palette size per icon
CONFIG = dict(hierarchical="stacked", mode="spline", filter_speckle=16,
              color_precision=8, layer_difference=4, corner_threshold=90, length_threshold=4.0,
              splice_threshold=45, path_precision=0)


def kmeans(x, n, rounds=30):
    rng = np.random.default_rng(0)            # fixed: the same input gives the same SVG
    centres = x[rng.choice(len(x), n, replace=False)]
    for _ in range(rounds):
        label = ((x[:, None] - centres[None]) ** 2).sum(-1).argmin(1)
        for j in range(n):
            if (label == j).any():
                centres[j] = x[label == j].mean(0)
    return centres


def flatten(im):
    """The icon at WORK x WORK: palette colours with smooth borders, alpha 0 or 255."""
    a = np.asarray(im.convert("RGBA")).astype(np.float32) / 255
    opaque = a[..., 3] > 0.5
    unique = len(np.unique(a[opaque][:, :3], axis=0))
    palette = kmeans(a[opaque][:, :3], min(COLOURS, unique))
    pm = a.copy()
    pm[..., :3] *= pm[..., 3:4]
    big = np.stack([np.asarray(Image.fromarray(pm[..., c]).resize((WORK, WORK), Image.BICUBIC))
                    for c in range(4)], -1)
    alpha = big[..., 3]
    rgb = (big[..., :3] / np.maximum(alpha, 1e-3)[..., None]).reshape(-1, 3)
    label = np.empty(len(rgb), int)
    for i in range(0, len(rgb), 65536):
        label[i:i + 65536] = ((rgb[i:i + 65536, None] - palette[None]) ** 2).sum(-1).argmin(1)
    out = (palette[label].reshape(WORK, WORK, 3) * 255).round().clip(0, 255).astype(np.uint8)
    return Image.fromarray(np.dstack([out, np.where(alpha > 0.5, 255, 0).astype(np.uint8)]))


def square(im):
    side = max(im.size)
    sq = Image.new("RGBA", (side, side), (0, 0, 0, 0))
    sq.paste(im, ((side - im.width) // 2, (side - im.height) // 2))
    return sq


def to_svg(png):
    src = square(Image.open(png).convert("RGBA"))
    flat = flatten(src)
    svg = vtracer.Config(**CONFIG).convert_pixels(flat.tobytes(), WORK, WORK)
    body = svg[svg.index("<path"):svg.rindex("</svg>")]
    body = re.sub(r'\s*transform="translate\(0,0\)"', "", body)
    name = os.path.basename(png)
    return (f'<?xml version="1.0" encoding="UTF-8"?>\n'
            f'<!-- {name} from emesene (GNU GPL v3 or later), vectorised by tools/emesene_svg.py -->\n'
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{src.width}" height="{src.width}" '
            f'viewBox="0 0 {WORK} {WORK}">\n{body.strip()}\n</svg>\n')


def render(svg_path, px):
    import wx.svg
    img = wx.svg.SVGimage.CreateFromFile(svg_path)
    raw = img.Rasterize(0, 0, px / img.width, px, px)
    return Image.frombytes("RGBA", (px, px), bytes(raw))


def sheet(names, out):
    """Per icon: original enlarged (pixels), SVG at 96, original 24, SVG 24, 36 and 48."""
    rows = []
    for n in names:
        orig = square(Image.open(os.path.join(EMESENE_DIR, n + ".png")).convert("RGBA"))
        svg = os.path.join(EMESENE_DIR, n + ".svg")
        rows.append([orig.resize((96, 96), Image.NEAREST), render(svg, 96), orig.resize((24, 24)),
                     render(svg, 24), render(svg, 36), render(svg, 48)])
    per_line, cell_w = 3, 96 * 2 + 24 * 2 + 36 + 48 + 70
    lines = (len(rows) + per_line - 1) // per_line
    img = Image.new("RGBA", (cell_w * per_line, 100 * lines), (255, 255, 255, 255))
    for i, cells in enumerate(rows):
        x, y = (i % per_line) * cell_w, (i // per_line) * 100
        for c in cells:
            img.alpha_composite(c, (x, y + (96 - c.height) // 2))
            x += c.width + 10
    img.save(out)


def main(args):
    out_sheet = None
    if "--sheet" in args:
        i = args.index("--sheet")
        out_sheet = args[i + 1]
        del args[i:i + 2]
    pngs = ([os.path.join(EMESENE_DIR, a + ".png") for a in args] if args
            else sorted(glob.glob(os.path.join(EMESENE_DIR, "*.png"))))
    total = 0
    for png in pngs:
        svg = to_svg(png)
        path = os.path.splitext(png)[0] + ".svg"
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(svg)
        total += len(svg)
        print(f"{os.path.basename(path):28} {len(svg) // 1024:4} KB")
    print(f"{len(pngs)} SVG's, {total // 1024} KB in total")
    if out_sheet:
        import wx
        app = wx.App(False)  # noqa: F841 (wx.svg needs an App)
        sheet([os.path.splitext(os.path.basename(p))[0] for p in pngs], out_sheet)
        print("contact sheet:", out_sheet)


if __name__ == "__main__":
    main(sys.argv[1:])

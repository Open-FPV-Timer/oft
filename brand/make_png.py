#!/usr/bin/env python3
"""Draw avatar.png and social.png with ImageMagick, from the same geometry as the SVGs.
(ImageMagick here has no SVG reader, so the shapes are drawn directly.)   ./make_png.py"""
import subprocess
INK, PAPER = "#14181c", "#e8ecef"

def mark(s, ox, oy, letters):
    p = lambda x, y: f"{ox + s * x:.2f},{oy + s * y:.2f}"
    d = [f"fill none stroke {PAPER} stroke-width {12 * s:.2f} arc {p(16, 16)} {p(64, 64)} -8,288",
         f"stroke-linecap round stroke-width {8 * s:.2f} line {p(40, 40)} {p(56.9, 25.9)}",
         f"stroke none fill {PAPER} roundrectangle {p(33, 1)} {p(47, 11)} {2 * s:.2f},{2 * s:.2f}",
         f"circle {p(40, 40)} {p(47, 40)}"]
    if letters:
        for x0, y0, x1, y1 in [(86, 10, 98, 70), (86, 10, 126, 22), (86, 34, 118, 46), (136, 10, 186, 22), (155, 10, 167, 70)]:
            d.append(f"rectangle {p(x0, y0)} {p(x1, y1)}")
    return " ".join(d)

def png(name, w, h, s, cx, cy, letters):
    k = 3  # draw large, then shrink, for smooth edges
    ox, oy = (w / 2 - s * cx) * k, (h / 2 - s * cy) * k
    subprocess.run(["magick", "-size", f"{w * k}x{h * k}", f"xc:{INK}", "-draw", mark(s * k, ox, oy, letters),
                    "-resize", f"{w}x{h}", "-strip", name], check=True)

png("avatar.png", 512, 512, 4.2, 40, 34.6, False)   # centred a little low, for the crown
png("social.png", 1280, 640, 4.4, 98, 36, True)

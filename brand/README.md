# OFT brand files

The OFT mark: the letters OFT with the O drawn as a stopwatch. It is one colour by design,
so it prints flush in two filaments, etches as PCB silkscreen and survives a 16 px tab icon.

| File | Use |
|---|---|
| `logo.svg` | The wordmark. Takes the colour of the text around it (`currentColor`), for inlining in a page |
| `logo-light.svg`, `logo-dark.svg` | The wordmark in a fixed colour, for a light or a dark background (README images) |
| `mark.svg` | The O alone, `currentColor` |
| `favicon.svg` | The O alone as a tab icon; dark on light themes, light on dark |
| `avatar.svg`, `avatar.png` | The O on a dark square, 512 px, with room for a round crop: the GitHub organisation picture |
| `social.svg`, `social.png` | The wordmark on dark, 1280 x 640: a repository's social preview |

Colours: ink `#14181c`, paper `#e8ecef`. Keep clear space of at least half the O's width
around the mark, and do not redraw the letters in a font.

The geometry, in the wordmark's units (capitals 60 tall, strokes 12): the O is a ring of
outer radius 30 and inner radius 18 with a 64 degree gap at the upper right, a 14 x 10 crown
on top, a hub of radius 7, and a hand 8 wide from the hub that stops level with the inside
of the ring. The case lid in `oft-hardware` draws the same shapes in OpenSCAD (`logo2d`).

The site copies `logo.svg` and `favicon.svg` from here (`site/build.py`); the Timer page
carries the tab icon inline, since it has to work with no internet. `./make_png.py` draws the two PNGs with ImageMagick from the same geometry.

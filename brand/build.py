#!/usr/bin/env python3
"""Build the Aperture brand assets (Ion mark).

Usage (needs: pip install fonttools brotli uharfbuzz; rsvg-convert on PATH):
  python brand/build.py web/node_modules/@fontsource-variable/inter/files/inter-latin-opsz-normal.woff2 brand
"""
import math, os, subprocess, sys
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen
import uharfbuzz as hb
import io

FONT, OUT = sys.argv[1], sys.argv[2]
os.makedirs(OUT, exist_ok=True)
BLACK, WHITE, ACCENT = "#000000", "#FFFFFF", "#0071E3"

# ---------- mark geometry (64x64) ----------
R, C = 23, 32
def pt(a):
    t = math.radians(a); return C + R * math.cos(t), C + R * math.sin(t)
s, e = pt(-15), pt(285)
ARC = f"M{s[0]:.2f} {s[1]:.2f}A{R} {R} 0 1 1 {e[0]:.2f} {e[1]:.2f}"
PX, PY = pt(-45)

def mark_body(fg, particle=None, pathlen=False):
    pl = ' pathLength="1"' if pathlen else ""
    return (f'<path class="arc" d="{ARC}" fill="none" stroke="{fg}" stroke-width="6.5" stroke-linecap="round"{pl}/>'
            f'<circle class="particle" cx="{PX:.2f}" cy="{PY:.2f}" r="4.6" fill="{particle or fg}"/>'
            f'<circle class="orb" cx="32" cy="32" r="9.5" fill="{fg}"/>')

def svg(vb, body, w=None, h=None, extra=""):
    size = f' width="{w}" height="{h}"' if w else ""
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{vb}"{size} role="img" aria-label="Aperture">'
            f'<title>Aperture</title>{extra}{body}</svg>\n')

def write(name, text):
    open(os.path.join(OUT, name), "w").write(text)

write("mark.svg", svg("0 0 64 64", mark_body(BLACK)))
write("mark-white.svg", svg("0 0 64 64", mark_body(WHITE)))
write("mark-accent.svg", svg("0 0 64 64", mark_body(BLACK, ACCENT)))
write("favicon.svg", svg("0 0 64 64", mark_body("currentColor"),
      extra='<style>svg{color:#000}@media (prefers-color-scheme:dark){svg{color:#fff}}</style>'))
write("animated-mark.svg", svg("0 0 64 64", mark_body("currentColor", pathlen=True), extra="""<style>
svg{color:#000}
@media (prefers-color-scheme:dark){svg{color:#fff}}
.arc{stroke-dasharray:1 1;animation:arc 1.1s cubic-bezier(.65,0,.35,1) both}
.particle{transform-origin:32px 32px;animation:spin 1.1s cubic-bezier(.65,0,.35,1) both}
.orb{transform-origin:32px 32px;animation:pop .7s cubic-bezier(.34,1.56,.64,1) .75s both}
@keyframes arc{from{stroke-dashoffset:1}to{stroke-dashoffset:0}}
@keyframes spin{from{transform:rotate(-300deg)}to{transform:none}}
@keyframes pop{from{transform:scale(0)}to{transform:none}}
@media (prefers-reduced-motion:reduce){.arc,.particle,.orb{animation:none}}
</style>"""))

# ---------- outlined wordmark ----------
ft = TTFont(FONT)
inst = instantiateVariableFont(ft, {"wght": 600, "opsz": 32})
buf = io.BytesIO(); inst.flavor = None; inst.save(buf); data = buf.getvalue()
inst = TTFont(io.BytesIO(data))
upm = inst["head"].unitsPerEm
gs = inst.getGlyphSet()
hbfont = hb.Font(hb.Face(hb.Blob(data)))

def text_path(text, size, x0, baseline, tracking_em=0.0):
    b = hb.Buffer(); b.add_str(text); b.guess_segment_properties()
    hb.shape(hbfont, b, {"kern": True, "liga": True})
    sc = size / upm; x = 0; parts = []
    order = inst.getGlyphOrder()
    for info, pos in zip(b.glyph_infos, b.glyph_positions):
        name = order[info.codepoint]
        pen = SVGPathPen(gs, ntos=lambda v: f"{v:.2f}".rstrip("0").rstrip("."))
        tp = TransformPen(pen, (sc, 0, 0, -sc, x0 + (x + pos.x_offset) * sc, baseline - pos.y_offset * sc))
        gs[name].draw(tp)
        parts.append(pen.getCommands())
        x += pos.x_advance + tracking_em * upm
    return "".join(parts), (x - tracking_em * upm) * sc

word, ww = text_path("Aperture", 36, 58, 44.5, -0.025)
LW = math.ceil(58 + ww + 1)

def lockup(fg, particle=None):
    body = (f'<g transform="translate(0 8) scale(.75)">{mark_body(fg, particle)}</g>'
            f'<path d="{word}" fill="{fg}"/>')
    return svg(f"0 0 {LW} 64", body)

write("lockup.svg", lockup(BLACK))
write("lockup-white.svg", lockup(WHITE))

# ---------- PNGs ----------
def png(svgtext, out, w, h):
    tmp = os.path.join(OUT, "_tmp.svg"); open(tmp, "w").write(svgtext)
    subprocess.run(["rsvg-convert", "-w", str(w), "-h", str(h), tmp, "-o", os.path.join(OUT, out)], check=True)
    os.remove(tmp)

def avatar(bg, fg, n=512):
    m = n * 0.6; o = (n - m) / 2
    return svg(f"0 0 {n} {n}", f'<rect width="{n}" height="{n}" fill="{bg}"/>'
               f'<g transform="translate({o} {o}) scale({m/64})">{mark_body(fg)}</g>', n, n)

png(avatar(WHITE, BLACK), "avatar-512.png", 512, 512)
png(avatar(BLACK, WHITE), "avatar-512-black.png", 512, 512)
png(svg("0 0 64 64", mark_body(BLACK)), "favicon-32.png", 32, 32)

# OG image: lockup centred on white, outlined tagline below
tag, tw = text_path("A modern, self-hosted UI for TeslaMate", 30, 0, 0)
scale = 640 / LW
lx, ly = (1200 - 640) / 2, 205
og_body = (f'<rect width="1200" height="630" fill="#fff"/>'
           f'<g transform="translate({lx} {ly}) scale({scale})">'
           f'<g transform="translate(0 8) scale(.75)">{mark_body(BLACK)}</g><path d="{word}" fill="#000"/></g>'
           f'<path transform="translate({(1200 - tw) / 2} {ly + 64 * scale + 62})" d="{tag}" fill="#6E6E73"/>')
png(svg("0 0 1200 630", og_body, 1200, 630), "og-image.png", 1200, 630)
print("lockup width", LW, "tagline", round(tw))

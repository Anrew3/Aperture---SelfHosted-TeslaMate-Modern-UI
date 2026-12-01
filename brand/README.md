# Aperture brand

The Aperture mark is **Ion**: a charge arc, a leading particle and a core orb. It shares its look with
Ion, the in-app assistant. The mark is used on **brand surfaces only**: the README, docs, the GitHub org, and
social cards. The Aperture app UI has no logo.

| File | Use |
| --- | --- |
| `mark.svg`, `mark-white.svg` | Mark on light / dark backgrounds |
| `mark-accent.svg` | Mark with the particle in accent blue (marketing only) |
| `lockup.svg`, `lockup-white.svg` | Mark + wordmark (Inter SemiBold, outlined, so no font is needed) |
| `animated-mark.svg` | The arc draws, then the orb pops in. Plays once and is static under `prefers-reduced-motion` |
| `favicon.svg`, `favicon-32.png` | Docs / demo favicon (the SVG switches to white in dark mode) |
| `avatar-512.png`, `avatar-512-black.png` | GitHub org avatar (white / black) |
| `og-image.png` | 1200×630 social card |

## Clear space
Keep clear space around the mark and lockup equal to the **orb's diameter** (about 30% of the mark's
height) on every side. Never put other elements inside the arc.

## Minimum size
- Mark: **16 px** (favicon). Below 24 px, use the mark without the wordmark.
- Lockup: **96 px wide** (about 30 px tall). If it has to be smaller, use the mark alone.

## Colours
| | Hex |
| --- | --- |
| Black | `#000000` |
| White | `#FFFFFF` |
| Accent | `#0071E3` (the particle only, optional) |

Use pure black on white or pure white on black. Don't recolour the whole mark blue, add gradients,
shadows or outlines, rotate it, or stretch it. The wordmark is never used without the mark, except in
running text.

## Rebuilding
The assets are generated from the geometry (64×64 grid: arc r 23 / stroke 6.5, orb r 9.5, particle r 4.6 at
−45°) and the Inter variable font in `web/node_modules/@fontsource-variable/inter` (wght 600, opsz 32),
outlined with fontTools + HarfBuzz and rendered with `rsvg-convert`. Run `brand/build.py` to rebuild them (the usage is in its docstring).

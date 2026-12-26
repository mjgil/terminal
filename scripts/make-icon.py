#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Malcom Gilbert
#
# SPDX-License-Identifier: 0BSD
"""Generate the terminal icon PNG (256x256).

No third-party dependencies: draws a rounded dark tile with a prompt chevron
and a cursor bar (the same glyph as `assets/terminal.svg`), then encodes a PNG
with zlib/struct. `scripts/install-apps.sh` turns this PNG into the macOS
`.icns` with `sips` and `iconutil`.
"""
import math
import struct
import sys
import zlib
from pathlib import Path

SIZE = 256

# Palette shared with apps/terminal/assets/terminal.svg.
TILE_TOP = (18, 20, 24)
TILE_BOTTOM = (28, 32, 40)
SCREEN = (28, 32, 40)
FRAME = (58, 65, 80)
CHEVRON = (158, 203, 255)
CURSOR = (200, 211, 224)


def png_bytes(width, height, pixels):
    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    raw = bytearray()
    for y in range(height):
        raw.append(0)
        raw.extend(pixels[y * width * 4:(y + 1) * width * 4])
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def rounded_rect_coverage(x, y, left, top, right, bottom, radius):
    """Anti-aliased coverage (0..1) of a rounded rectangle at pixel (x, y)."""
    cx = min(max(x + 0.5, left + radius), right - radius)
    cy = min(max(y + 0.5, top + radius), bottom - radius)
    dx = x + 0.5 - cx
    dy = y + 0.5 - cy
    dist = math.hypot(dx, dy)
    if dist <= radius:
        return 1.0
    return max(0.0, 1.0 - (dist - radius))


def stroke_coverage(x, y, ax, ay, bx, by, width):
    """Anti-aliased coverage of a round-capped line segment."""
    px, py = x + 0.5 - ax, y + 0.5 - ay
    vx, vy = bx - ax, by - ay
    length_sq = vx * vx + vy * vy
    t = 0.0 if length_sq == 0 else max(0.0, min(1.0, (px * vx + py * vy) / length_sq))
    dist = math.hypot(px - vx * t, py - vy * t)
    half = width / 2.0
    if dist <= half:
        return 1.0
    return max(0.0, 1.0 - (dist - half))


def put(pix, size, x, y, rgb, alpha):
    if not (0 <= x < size and 0 <= y < size) or alpha <= 0.0:
        return
    i = (y * size + x) * 4
    sa = pix[i + 3] / 255.0
    na = alpha + sa * (1.0 - alpha)
    if na <= 0.0:
        return
    for k in range(3):
        pix[i + k] = int((rgb[k] * alpha + pix[i + k] * sa * (1.0 - alpha)) / na)
    pix[i + 3] = int(na * 255)


def render(size):
    pix = bytearray(size * size * 4)
    s = size / 256.0  # scale factor relative to the 256px design grid

    # Rounded tile: the outer 28px margin is transparent, the tile is 200x200
    # centred like the SVG's `rect rx=32`.
    tile_left, tile_top = 28 * s, 28 * s
    tile_right, tile_bottom = size - 28 * s, size - 28 * s
    tile_radius = 32 * s
    for y in range(size):
        for x in range(size):
            cov = rounded_rect_coverage(x, y, tile_left, tile_top, tile_right, tile_bottom, tile_radius)
            if cov > 0.0:
                t = (y - tile_top) / max(1.0, tile_bottom - tile_top)
                rgb = tuple(
                    int(TILE_TOP[k] + (TILE_BOTTOM[k] - TILE_TOP[k]) * t) for k in range(3)
                )
                put(pix, size, x, y, rgb, cov)

    # Screen panel: x=44..212, y=56..200, radius 16, 6px frame.
    panel_left, panel_top = 44 * s, 56 * s
    panel_right, panel_bottom = size - 44 * s, size - 56 * s
    panel_radius = 16 * s
    for y in range(size):
        for x in range(size):
            cov = rounded_rect_coverage(x, y, panel_left, panel_top, panel_right, panel_bottom, panel_radius)
            if cov > 0.0:
                put(pix, size, x, y, FRAME, cov)
            inner = rounded_rect_coverage(
                x,
                y,
                panel_left + 6 * s,
                panel_top + 6 * s,
                panel_right - 6 * s,
                panel_bottom - 6 * s,
                max(0.0, panel_radius - 6 * s),
            )
            if inner > 0.0:
                put(pix, size, x, y, SCREEN, inner)

    # Prompt chevron `>`: (64,96) -> (96,128) -> (64,160), 12px stroke.
    chevron = [(64 * s, 96 * s), (96 * s, 128 * s), (64 * s, 160 * s)]
    # Cursor bar: x=112..188, y=150..162, radius 6.
    bar_left, bar_top = 112 * s, 150 * s
    bar_right, bar_bottom = 188 * s, 162 * s
    for y in range(size):
        for x in range(size):
            cov = 0.0
            cov = max(
                cov,
                stroke_coverage(x, y, chevron[0][0], chevron[0][1], chevron[1][0], chevron[1][1], 12 * s),
            )
            cov = max(
                cov,
                stroke_coverage(x, y, chevron[1][0], chevron[1][1], chevron[2][0], chevron[2][1], 12 * s),
            )
            if cov > 0.0:
                put(pix, size, x, y, CHEVRON, cov)
            bar = rounded_rect_coverage(
                x, y, bar_left, bar_top, bar_right, bar_bottom, max(0.0, 6 * s)
            )
            if bar > 0.0:
                put(pix, size, x, y, CURSOR, bar)
    return pix


def main():
    default = (
        Path(__file__).resolve().parent.parent / "apps/terminal/assets/terminal.png"
    )
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else default
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(png_bytes(SIZE, SIZE, render(SIZE)))
    print(f"wrote {out}")


if __name__ == "__main__":
    main()

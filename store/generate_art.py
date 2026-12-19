#!/usr/bin/env python3
"""Generate Gizlet Store listing art for Shelf Launcher using pure Python (zero external deps):
  - store/icon.png    (512x512 opaque full-bleed square, legible at 64x64)
  - store/pattern.png (512x512 RGBA transparent seamless tile for #476B00 Store card & header)
  - store/cover.png   (1920x1080 opaque full-bleed 16:9 key art, legible at 640x360)

SPDX-License-Identifier: GPL-3.0-only
"""

import math
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STORE = ROOT / "store"
ICONS = ROOT / "assets/system-icons"


def read_png_rgba(path: Path) -> tuple[int, int, bytearray]:
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos = 8
    w = h = bit_depth = color_type = 0
    idat = bytearray()
    plte = b""
    trns = b""
    while pos < len(data):
        ln, tp = struct.unpack(">I4s", data[pos : pos + 8])
        body = data[pos + 8 : pos + 8 + ln]
        pos += 12 + ln
        if tp == b"IHDR":
            w, h, bit_depth, color_type, comp, flt, interlace = struct.unpack(">IIBBBBB", body)
            assert bit_depth == 8 and comp == 0 and flt == 0 and interlace == 0
        elif tp == b"PLTE":
            plte = body
        elif tp == b"tRNS":
            trns = body
        elif tp == b"IDAT":
            idat.extend(body)
        elif tp == b"IEND":
            break

    raw = zlib.decompress(bytes(idat))
    bpp = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[color_type]
    stride = w * bpp
    recon = bytearray(h * stride)

    def paeth(a: int, b: int, c: int) -> int:
        p = a + b - c
        pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
        if pa <= pb and pa <= pc:
            return a
        return b if pb <= pc else c

    i = 0
    for y in range(h):
        ftype = raw[i]
        i += 1
        row_off = y * stride
        prev_off = (y - 1) * stride
        for x in range(stride):
            v = raw[i]
            i += 1
            a = recon[row_off + x - bpp] if x >= bpp else 0
            b = recon[prev_off + x] if y > 0 else 0
            c = recon[prev_off + x - bpp] if (y > 0 and x >= bpp) else 0
            if ftype == 0:
                val = v
            elif ftype == 1:
                val = (v + a) & 0xFF
            elif ftype == 2:
                val = (v + b) & 0xFF
            elif ftype == 3:
                val = (v + ((a + b) >> 1)) & 0xFF
            elif ftype == 4:
                val = (v + paeth(a, b, c)) & 0xFF
            else:
                raise ValueError(f"unsupported filter {ftype}")
            recon[row_off + x] = val

    out = bytearray(w * h * 4)
    if color_type == 6:
        out[:] = recon
    elif color_type == 2:
        for p in range(w * h):
            out[p * 4 : p * 4 + 3] = recon[p * 3 : p * 3 + 3]
            out[p * 4 + 3] = 255
    elif color_type == 3:
        for p in range(w * h):
            idx = recon[p]
            out[p * 4 : p * 4 + 3] = plte[idx * 3 : idx * 3 + 3]
            out[p * 4 + 3] = trns[idx] if idx < len(trns) else 255
    else:
        raise ValueError(f"unsupported color_type {color_type}")
    return w, h, out


def _png_chunk(tag: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(tag + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)


def write_png_rgb_opaque(path: Path, w: int, h: int, rgba: bytearray) -> None:
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        base = y * w * 4
        for x in range(w):
            o = base + x * 4
            raw.extend((rgba[o], rgba[o + 1], rgba[o + 2]))
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + _png_chunk(b"IEND", b"")
    )
    path.write_bytes(png)


def write_png_rgba(path: Path, w: int, h: int, rgba: bytearray) -> None:
    raw = bytearray()
    stride = w * 4
    for y in range(h):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + _png_chunk(b"IEND", b"")
    )
    path.write_bytes(png)


class CanvasBuf:
    def __init__(self, w: int, h: int, bg: tuple[int, int, int, int]):
        self.w = w
        self.h = h
        self.buf = bytearray(w * h * 4)
        r, g, b, a = bg
        row = bytes((r, g, b, a)) * w
        for y in range(h):
            self.buf[y * w * 4 : (y + 1) * w * 4] = row

    def blend_px(self, x: int, y: int, r: int, g: int, b: int, a: int) -> None:
        if x < 0 or y < 0 or x >= self.w or y >= self.h or a <= 0:
            return
        o = (y * self.w + x) * 4
        da = self.buf[o + 3]
        if a >= 255 or da == 0:
            self.buf[o] = r
            self.buf[o + 1] = g
            self.buf[o + 2] = b
            self.buf[o + 3] = min(255, a)
        else:
            sa = a / 255.0
            da_f = da / 255.0
            out_a = sa + da_f * (1.0 - sa)
            if out_a <= 0.0:
                return
            self.buf[o] = int((r * sa + self.buf[o] * da_f * (1.0 - sa)) / out_a)
            self.buf[o + 1] = int((g * sa + self.buf[o + 1] * da_f * (1.0 - sa)) / out_a)
            self.buf[o + 2] = int((b * sa + self.buf[o + 2] * da_f * (1.0 - sa)) / out_a)
            self.buf[o + 3] = int(round(out_a * 255.0))

    def fill_rect(self, x0: int, y0: int, w: int, h: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        xa = max(0, x0)
        xb = min(self.w, x0 + w)
        ya = max(0, y0)
        yb = min(self.h, y0 + h)
        if a == 255:
            row = bytes((r, g, b, 255)) * (xb - xa)
            for y in range(ya, yb):
                o = (y * self.w + xa) * 4
                self.buf[o : o + (xb - xa) * 4] = row
        else:
            for y in range(ya, yb):
                for x in range(xa, xb):
                    self.blend_px(x, y, r, g, b, a)

    def fill_rounded(self, x0: int, y0: int, w: int, h: int, rad: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        rad = min(rad, w // 2, h // 2)
        xa, xb = max(0, x0), min(self.w, x0 + w)
        ya, yb = max(0, y0), min(self.h, y0 + h)
        for y in range(ya, yb):
            dy = 0.0
            if y < y0 + rad:
                dy = (y0 + rad) - (y + 0.5)
            elif y >= y0 + h - rad:
                dy = (y + 0.5) - (y0 + h - rad)
            for x in range(xa, xb):
                dx = 0.0
                if x < x0 + rad:
                    dx = (x0 + rad) - (x + 0.5)
                elif x >= x0 + w - rad:
                    dx = (x + 0.5) - (x0 + w - rad)
                if dx <= 0.0 or dy <= 0.0:
                    cov = 1.0
                else:
                    dist = math.hypot(dx, dy)
                    cov = max(0.0, min(1.0, rad + 0.5 - dist))
                if cov > 0.0:
                    self.blend_px(x, y, r, g, b, int(round(a * cov)))

    def fill_circle(self, cx: int, cy: int, rad: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        for y in range(max(0, cy - rad - 1), min(self.h, cy + rad + 2)):
            dy = (y + 0.5) - cy
            for x in range(max(0, cx - rad - 1), min(self.w, cx + rad + 2)):
                dx = (x + 0.5) - cx
                dist = math.hypot(dx, dy)
                cov = max(0.0, min(1.0, rad + 0.5 - dist))
                if cov > 0.0:
                    self.blend_px(x, y, r, g, b, int(round(a * cov)))

    def fill_oval_soft(self, cx: int, cy: int, rx: int, ry: int, col: tuple[int, int, int, int]) -> None:
        r, g, b, a = col
        for y in range(max(0, cy - ry), min(self.h, cy + ry + 1)):
            ny = (y - cy) / max(1, ry)
            for x in range(max(0, cx - rx), min(self.w, cx + rx + 1)):
                nx = (x - cx) / max(1, rx)
                d2 = nx * nx + ny * ny
                if d2 < 1.0:
                    cov = (1.0 - d2) ** 2
                    self.blend_px(x, y, r, g, b, int(round(a * cov)))

    def blit_nearest(
        self,
        sw: int,
        sh: int,
        src: bytearray,
        dx: int,
        dy: int,
        dw: int,
        dh: int,
        alpha_mul: float = 1.0,
    ) -> None:
        for y in range(dh):
            sy = (y * sh) // dh
            py = dy + y
            if py < 0 or py >= self.h:
                continue
            for x in range(dw):
                px = dx + x
                if px < 0 or px >= self.w:
                    continue
                sx = (x * sw) // dw
                so = (sy * sw + sx) * 4
                sa = int(src[so + 3] * alpha_mul)
                if sa > 0:
                    self.blend_px(px, py, src[so], src[so + 1], src[so + 2], sa)


# Crisp 5x7 pixel bitmap font for clean bold cover title
FONT_5X7 = {
    "S": ["01111", "10000", "10000", "01110", "00001", "00001", "11110"],
    "H": ["10001", "10001", "10001", "11111", "10001", "10001", "10001"],
    "E": ["11111", "10000", "10000", "11110", "10000", "10000", "11111"],
    "L": ["10000", "10000", "10000", "10000", "10000", "10000", "11111"],
    "F": ["11111", "10000", "10000", "11110", "10000", "10000", "10000"],
    "A": ["01110", "10001", "10001", "11111", "10001", "10001", "10001"],
    "U": ["10001", "10001", "10001", "10001", "10001", "10001", "01110"],
    "N": ["10001", "11001", "10101", "10011", "10001", "10001", "10001"],
    "C": ["01111", "10000", "10000", "10000", "10000", "10000", "01111"],
    "R": ["11110", "10001", "10001", "11110", "10100", "10010", "10001"],
    " ": ["00000", "00000", "00000", "00000", "00000", "00000", "00000"],
}


def draw_pixel_text(cv: CanvasBuf, text: str, x: int, y: int, px: int, col: tuple[int, int, int, int]) -> None:
    cx = x
    for ch in text.upper():
        g = FONT_5X7.get(ch, FONT_5X7[" "])
        for ry, row in enumerate(g):
            for rx, bit in enumerate(row):
                if bit == "1":
                    cv.fill_rect(cx + rx * px, y + ry * px, px, px, col)
        cx += 6 * px


def generate_icon() -> None:
    """512x512 full-bleed opaque icon: warm cream upper canvas, deep charcoal shelf ledge,
    vibrant lime focus pill, and bold centered pixel handheld — crisp at 64x64 and 512x512
    with zero inner rounded frame so Gizlet's rounded crop never double-borders."""
    cv = CanvasBuf(512, 512, (238, 236, 226, 255))  # ZyperOS warm paper full-bleed

    # Soft warm ambient highlight behind the handheld
    cv.fill_oval_soft(256, 208, 240, 210, (255, 255, 250, 140))
    # Subtle olive-lime corner warmth (stays full-bleed opaque to edges)
    cv.fill_oval_soft(80, 64, 210, 180, (190, 242, 60, 28))

    # Full-bleed deep charcoal lower shelf ledge (clean horizontal split)
    cv.fill_rect(0, 386, 512, 126, (25, 28, 26, 255))
    # Crisp 6px top accent highlight line along shelf edge
    cv.fill_rect(0, 382, 512, 6, (71, 107, 0, 255))

    # Soft ambient shadow beneath handheld on the shelf
    cv.fill_oval_soft(256, 366, 118, 22, (17, 19, 16, 70))

    # Huge, unmistakable pixel handheld centered cleanly away from outer corners
    sw, sh, native = read_png_rgba(ICONS / "NATIVE-still.png")
    cv.blit_nearest(sw, sh, native, 104, 52, 304, 304)

    # Bold signature Lime focus bar on the dark shelf ledge (super clear at 64x64!)
    cv.fill_rounded(132, 424, 248, 34, 17, (190, 242, 60, 255))

    write_png_rgb_opaque(STORE / "icon.png", 512, 512, cv.buf)
    print("Wrote store/icon.png (512x512 opaque full-bleed)")


def generate_pattern() -> None:
    """512x512 RGBA transparent seamless repeating tile for the #476B00 Store cartridge
    shell (128 CSS px repeat) and listing header (256 CSS px repeat)."""
    cv = CanvasBuf(512, 512, (0, 0, 0, 0))

    # Subtle 128x128 repeating brick grid of pixel shelf bars, tiny cartridge outlines & D-pad crosses.
    white_faint = (255, 255, 255, 24)
    lime_faint = (190, 242, 60, 28)

    def draw_motif(cx: int, cy: int, accent: bool) -> None:
        col = lime_faint if accent else white_faint
        # Minimal pixel cartridge / shelf silhouette (28x32)
        cv.fill_rounded(cx - 14, cy - 16, 28, 24, 5, col)
        # Signature shelf bar underneath
        cv.fill_rounded(cx - 10, cy + 12, 20, 4, 2, lime_faint if not accent else white_faint)

    def draw_dpad(cx: int, cy: int) -> None:
        cv.fill_rounded(cx - 8, cy - 2, 16, 4, 2, white_faint)
        cv.fill_rounded(cx - 2, cy - 8, 4, 16, 2, white_faint)

    cell = 128
    for row in range(4):
        for col_i in range(4):
            ox = col_i * cell
            oy = row * cell
            # Primary shelf badge at (32, 32)
            draw_motif(ox + 32, oy + 32, (row + col_i) % 2 == 0)
            # Offset D-pad dot cross at (96, 32)
            draw_dpad(ox + 96, oy + 32)
            # Half-step staggered shelf badge at (96, 96)
            draw_motif(ox + 96, oy + 96, (row + col_i) % 2 == 1)
            # Offset D-pad cross at (32, 96)
            draw_dpad(ox + 32, oy + 96)

    write_png_rgba(STORE / "pattern.png", 512, 512, cv.buf)
    print(f"Wrote store/pattern.png (512x512 seamless RGBA, {(STORE / 'pattern.png').stat().st_size} bytes)")


def generate_cover() -> None:
    """1920x1080 full-bleed 16:9 key art showcasing Shelf Launcher's pixel console shelf
    and Light/Dark dual personality."""
    W, H = 1920, 1080
    cv = CanvasBuf(W, H, (234, 232, 222, 255))  # ZyperOS warm paper ground

    # Right half dark Salt & Pepper split panel
    cv.fill_rect(1020, 0, 900, H, (17, 19, 16, 255))
    # Soft ambient glows behind consoles on dark side
    cv.fill_oval_soft(1470, 480, 440, 380, (190, 242, 60, 34))
    cv.fill_oval_soft(1640, 290, 280, 240, (63, 212, 192, 24))

    # Vertical lime accent divider beam
    cv.fill_rect(1012, 0, 16, H, (190, 242, 60, 255))

    # Left side (Light Warm): Bold geometric brand mark + clean title
    cv.fill_rounded(110, 178, 136, 20, 10, (71, 107, 0, 255))
    draw_pixel_text(cv, "SHELF", 110, 244, 22, (26, 28, 26, 255))
    draw_pixel_text(cv, "LAUNCHER", 110, 444, 15, (61, 64, 62, 255))

    # Vibrant Lime pill accent bar under title
    cv.fill_rounded(110, 594, 420, 26, 13, (190, 242, 60, 255))
    cv.fill_rounded(110, 594, 128, 26, 13, (71, 107, 0, 255))

    # Collector dock of 4 crisp pixel sprites along lower-left shelf
    dock_keys = ["FAVORITES", "RECENTS", "PORTS", "APPS"]
    for idx, key in enumerate(dock_keys):
        sw, sh, data = read_png_rgba(ICONS / f"{key}-still.png")
        tx = 110 + idx * 212
        ty = 696
        cv.fill_rounded(tx, ty + 8, 184, 184, 30, (17, 19, 16, 24))
        cv.fill_rounded(tx, ty, 184, 184, 30, (248, 247, 242, 255))
        if idx == 2:
            cv.fill_rounded(tx + 46, ty + 200, 92, 12, 6, (71, 107, 0, 255))
        cv.blit_nearest(sw, sh, data, tx + 28, ty + 28, 128, 128)

    # Right side (Dark Salt & Pepper): Hero console showcase shelf
    cv.fill_rounded(1175, 130, 600, 466, 44, (29, 32, 30, 255))
    cv.fill_oval_soft(1475, 514, 145, 22, (0, 0, 0, 100))
    cv.fill_rounded(1365, 550, 220, 14, 7, (190, 242, 60, 255))

    hero_specs = [
        ("NATIVE", 1295, 160, 360, 255),
        ("GBA", 1100, 626, 260, 245),
        ("SNES", 1365, 656, 240, 245),
        ("PSP", 1605, 616, 250, 245),
    ]
    for key, hx, hy, hsz, alpha in hero_specs:
        sw, sh, data = read_png_rgba(ICONS / f"{key}-still.png")
        cv.blit_nearest(sw, sh, data, hx, hy, hsz, hsz, alpha / 255.0)

    # Bottom console shelf bar on dark side
    cv.fill_rounded(1088, 916, 764, 16, 8, (48, 52, 51, 255))
    cv.fill_rounded(1355, 916, 230, 16, 8, (190, 242, 60, 255))

    write_png_rgb_opaque(STORE / "cover.png", W, H, cv.buf)
    print("Wrote store/cover.png (1920x1080 opaque)")


def main() -> None:
    STORE.mkdir(parents=True, exist_ok=True)
    generate_icon()
    generate_pattern()
    generate_cover()


if __name__ == "__main__":
    main()

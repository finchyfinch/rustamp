"""Composite pixel-exact reference renders of the classic Winamp windows
straight out of a .wsz skin, using the documented sprite map + layout.

This is the ground truth the Rust renderer in crates/rustamp-ui is written
against: if RustAmp's output differs from these PNGs, RustAmp is wrong.

    python render_reference.py ../../assets/skins/base-2.91.wsz ../screenshots
"""
import io
import os
import sys
import zipfile

from PIL import Image, ImageDraw, ImageFont

# ---------------------------------------------------------------- sprite map
# name -> (sheet, x, y, w, h)
S = {}


def spr(sheet, name, x, y, w, h):
    S[name] = (sheet, x, y, w, h)


spr("MAIN", "MAIN_BG", 0, 0, 275, 116)
for i, n in enumerate(["PREVIOUS", "PLAY", "PAUSE", "STOP"]):
    spr("CBUTTONS", n, i * 23, 0, 23, 18)
    spr("CBUTTONS", n + "_ACTIVE", i * 23, 18, 23, 18)
spr("CBUTTONS", "NEXT", 92, 0, 23, 18)
spr("CBUTTONS", "NEXT_ACTIVE", 92, 18, 22, 18)
spr("CBUTTONS", "EJECT", 114, 0, 22, 16)
spr("CBUTTONS", "EJECT_ACTIVE", 114, 16, 22, 16)

spr("TITLEBAR", "TITLE_BAR", 27, 15, 275, 14)
spr("TITLEBAR", "TITLE_BAR_SELECTED", 27, 0, 275, 14)
spr("TITLEBAR", "SHADE_BG", 27, 42, 275, 14)
spr("TITLEBAR", "SHADE_BG_SELECTED", 27, 29, 275, 14)
spr("TITLEBAR", "OPTIONS", 0, 0, 9, 9)
spr("TITLEBAR", "OPTIONS_DOWN", 0, 9, 9, 9)
spr("TITLEBAR", "MINIMIZE", 9, 0, 9, 9)
spr("TITLEBAR", "MINIMIZE_DOWN", 9, 9, 9, 9)
spr("TITLEBAR", "SHADE_BTN", 0, 18, 9, 9)
spr("TITLEBAR", "SHADE_BTN_DOWN", 9, 18, 9, 9)
spr("TITLEBAR", "CLOSE", 18, 0, 9, 9)
spr("TITLEBAR", "CLOSE_DOWN", 18, 9, 9, 9)
spr("TITLEBAR", "CLUTTER_BG", 304, 0, 8, 43)

spr("SHUFREP", "SHUFFLE", 28, 0, 47, 15)
spr("SHUFREP", "SHUFFLE_ON", 28, 30, 47, 15)
spr("SHUFREP", "REPEAT", 0, 0, 28, 15)
spr("SHUFREP", "REPEAT_ON", 0, 30, 28, 15)
spr("SHUFREP", "EQ_BTN", 0, 61, 23, 12)
spr("SHUFREP", "EQ_BTN_ON", 0, 73, 23, 12)
spr("SHUFREP", "PL_BTN", 23, 61, 23, 12)
spr("SHUFREP", "PL_BTN_ON", 23, 73, 23, 12)

spr("POSBAR", "POS_BG", 0, 0, 248, 10)
spr("POSBAR", "POS_THUMB", 248, 0, 29, 10)
spr("MONOSTER", "STEREO", 0, 12, 29, 12)
spr("MONOSTER", "STEREO_ON", 0, 0, 29, 12)
spr("MONOSTER", "MONO", 29, 12, 27, 12)
spr("MONOSTER", "MONO_ON", 29, 0, 27, 12)
spr("PLAYPAUS", "PLAYING", 0, 0, 9, 9)
spr("PLAYPAUS", "PAUSED", 9, 0, 9, 9)
spr("PLAYPAUS", "STOPPED", 18, 0, 9, 9)
for d in range(10):
    spr("NUMBERS", "DIGIT_%d" % d, d * 9, 0, 9, 13)

spr("EQMAIN", "EQ_BG", 0, 0, 275, 116)
spr("EQMAIN", "EQ_TITLE", 0, 149, 275, 14)
spr("EQMAIN", "EQ_TITLE_SELECTED", 0, 134, 275, 14)
spr("EQMAIN", "EQ_THUMB", 0, 164, 11, 11)
spr("EQMAIN", "EQ_ON", 10, 119, 26, 12)
spr("EQMAIN", "EQ_ON_SELECTED", 69, 119, 26, 12)
spr("EQMAIN", "EQ_AUTO", 36, 119, 32, 12)
spr("EQMAIN", "EQ_AUTO_SELECTED", 95, 119, 32, 12)
spr("EQMAIN", "EQ_PRESETS", 224, 164, 44, 12)
spr("EQMAIN", "EQ_CLOSE", 0, 116, 9, 9)
spr("EQMAIN", "EQ_GRAPH_BG", 0, 294, 113, 19)
spr("EQMAIN", "EQ_PREAMP_LINE", 0, 314, 113, 1)

spr("PLEDIT", "PL_TOP_LEFT", 0, 0, 25, 20)
spr("PLEDIT", "PL_TITLE", 26, 0, 100, 20)
spr("PLEDIT", "PL_TOP_TILE", 127, 0, 25, 20)
spr("PLEDIT", "PL_TOP_RIGHT", 153, 0, 25, 20)
spr("PLEDIT", "PL_LEFT_TILE", 0, 42, 12, 29)
spr("PLEDIT", "PL_RIGHT_TILE", 31, 42, 20, 29)
spr("PLEDIT", "PL_BOTTOM_LEFT", 0, 72, 125, 38)
spr("PLEDIT", "PL_BOTTOM_RIGHT", 126, 72, 150, 38)
spr("PLEDIT", "PL_BOTTOM_TILE", 179, 0, 25, 38)
spr("PLEDIT", "PL_SCROLL_HANDLE", 52, 53, 8, 18)

# 5x6 bitmap font laid out in TEXT.BMP as three rows of glyphs.
# Index 28/29 of the first row are unused filler; the space glyph is at 30.
FONT_ROWS = [
    "abcdefghijklmnopqrstuvwxyz\"@\x00\x01 ",
    "0123456789….:()-'!_+\\/[]^&%,=$#",
    "ÅÖÄ?*",
]


def load_bmp(raw):
    """Decode a Windows BMP, including the BI_RLE8/BI_RLE4 variants that real
    Winamp skins ship and that Pillow refuses. Tolerates truncated pixel data.
    """
    import struct

    pixel_off = struct.unpack_from("<I", raw, 10)[0]
    hdr_size = struct.unpack_from("<I", raw, 14)[0]
    if hdr_size < 40:  # BITMAPCOREHEADER
        w, h = struct.unpack_from("<hh", raw, 18)
        bpp, compression, clr_used = struct.unpack_from("<H", raw, 24)[0], 0, 0
        pal_off, pal_entry = 14 + hdr_size, 3
    else:
        w, h = struct.unpack_from("<ii", raw, 18)
        bpp = struct.unpack_from("<H", raw, 28)[0]
        compression = struct.unpack_from("<I", raw, 30)[0]
        clr_used = struct.unpack_from("<I", raw, 46)[0]
        pal_off, pal_entry = 14 + hdr_size, 4
    top_down = h < 0
    h = abs(h)

    palette = []
    if bpp <= 8:
        n = clr_used or (1 << bpp)
        for i in range(n):
            o = pal_off + i * pal_entry
            if o + 3 > len(raw):
                break
            b, g, r = raw[o], raw[o + 1], raw[o + 2]
            palette.append((r, g, b))
        while len(palette) < (1 << bpp):
            palette.append((0, 0, 0))

    idx = bytearray(w * h)  # palette indices, top-down
    data = raw[pixel_off:]

    def put(x, y, v):
        yy = y if top_down else h - 1 - y
        if 0 <= x < w and 0 <= yy < h:
            idx[yy * w + x] = v

    if compression in (1, 2):  # BI_RLE8 / BI_RLE4
        nibble = compression == 2
        p, x, y = 0, 0, 0
        while p + 1 < len(data) and y < h:
            count, val = data[p], data[p + 1]
            p += 2
            if count:  # encoded run
                for i in range(count):
                    v = val
                    if nibble:
                        v = (val >> 4) if i % 2 == 0 else (val & 0xF)
                    put(x, y, v)
                    x += 1
            elif val == 0:  # end of line
                x, y = 0, y + 1
            elif val == 1:  # end of bitmap
                break
            elif val == 2:  # delta
                if p + 1 < len(data):
                    x += data[p]
                    y += data[p + 1]
                p += 2
            else:  # absolute run
                run = val
                if nibble:
                    for i in range(run):
                        byte = data[p + i // 2] if p + i // 2 < len(data) else 0
                        put(x, y, (byte >> 4) if i % 2 == 0 else (byte & 0xF))
                        x += 1
                    p += (run + 1) // 2
                else:
                    for i in range(run):
                        put(x, y, data[p + i] if p + i < len(data) else 0)
                        x += 1
                    p += run
                p += p & 1  # runs are word-aligned
    elif bpp <= 8:
        stride = ((w * bpp + 31) // 32) * 4
        per_byte = 8 // bpp
        mask = (1 << bpp) - 1
        for y in range(h):
            row = y * stride
            for x in range(w):
                o = row + x // per_byte
                if o >= len(data):
                    break
                shift = 8 - bpp * (x % per_byte + 1)
                put(x, y, (data[o] >> shift) & mask)
    else:
        # 16/24/32bpp: hand straight to Pillow, which copes fine with these.
        return Image.open(io.BytesIO(raw)).convert("RGBA")

    out = Image.new("RGBA", (w, h))
    out.putdata([palette[v] + (255,) for v in idx])
    return out


class Skin:
    def __init__(self, path):
        z = zipfile.ZipFile(path)
        self.sheets = {}
        self.pledit = {}
        for n in z.namelist():
            base = os.path.basename(n).upper()
            if base.endswith(".BMP"):
                self.sheets[base[:-4]] = load_bmp(z.read(n))
            elif base == "PLEDIT.TXT":
                for line in z.read(n).decode("latin-1").splitlines():
                    if "=" in line:
                        k, v = line.split("=", 1)
                        self.pledit[k.strip().lower()] = v.strip()

    def sprite(self, name):
        sheet, x, y, w, h = S[name]
        img = self.sheets.get(sheet)
        out = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        if img is None:
            return out
        # Clamp to sheet bounds; plenty of real skins ship undersized sheets.
        box = (x, y, min(x + w, img.width), min(y + h, img.height))
        if box[2] <= box[0] or box[3] <= box[1]:
            return out
        out.paste(img.crop(box), (0, 0))
        return out

    def blit(self, dst, name, x, y):
        dst.paste(self.sprite(name), (x, y))

    def char(self, ch):
        ch = ch.lower()
        img = self.sheets.get("TEXT")
        if img is None:
            return Image.new("RGBA", (5, 6))
        for r, row in enumerate(FONT_ROWS):
            c = row.find(ch)
            if c >= 0:
                return img.crop((c * 5, r * 6, c * 5 + 5, r * 6 + 6))
        return img.crop((150, 0, 155, 6))

    def text(self, dst, s, x, y, maxchars=None):
        if maxchars:
            s = s[:maxchars]
        for i, ch in enumerate(s):
            dst.paste(self.char(ch), (x + i * 5, y))

    def digits(self, dst, s, x, y):
        for i, ch in enumerate(s):
            if ch.isdigit():
                dst.paste(self.sprite("DIGIT_" + ch), (x + i * 12, y))


def render_main(sk, title="1. dj mike llama - llama whippin' intro",
                mins="04", secs="20", kbps="128", khz="44", playing=True):
    c = Image.new("RGBA", (275, 116))
    sk.blit(c, "MAIN_BG", 0, 0)
    sk.blit(c, "TITLE_BAR_SELECTED", 0, 0)
    sk.blit(c, "OPTIONS", 6, 3)
    sk.blit(c, "MINIMIZE", 244, 3)
    sk.blit(c, "SHADE_BTN", 254, 3)
    sk.blit(c, "CLOSE", 264, 3)
    sk.blit(c, "CLUTTER_BG", 10, 22)
    sk.blit(c, "PLAYING" if playing else "STOPPED", 26, 28)
    sk.digits(c, mins, 48, 26)  # 9px glyph on a 12px pitch
    sk.digits(c, secs, 78, 26)
    sk.text(c, title, 111, 24, 30)
    sk.text(c, kbps, 111, 43, 3)
    sk.text(c, khz, 156, 43, 2)
    sk.blit(c, "MONO", 212, 41)
    sk.blit(c, "STEREO_ON", 239, 41)

    # volume / balance wells are 28-frame strips on a 15px vertical pitch
    vol_frame, bal_frame = 20, 0
    vol = sk.sheets.get("VOLUME")
    if vol:
        c.paste(vol.crop((0, vol_frame * 15, 68, vol_frame * 15 + 13)), (107, 57))
        c.paste(vol.crop((15, 422, 29, 433)), (107 + round(vol_frame / 27 * 51), 58))
    bal = sk.sheets.get("BALANCE")
    if bal:
        c.paste(bal.crop((9, bal_frame * 15, 47, bal_frame * 15 + 13)), (177, 57))
        c.paste(bal.crop((15, 422, 29, 433)), (177 + 12, 58))

    sk.blit(c, "EQ_BTN_ON", 219, 58)
    sk.blit(c, "PL_BTN_ON", 242, 58)
    sk.blit(c, "POS_BG", 16, 72)
    sk.blit(c, "POS_THUMB", 16 + 80, 72)
    for name, x in (("PREVIOUS", 16), ("PLAY", 39), ("PAUSE", 62),
                    ("STOP", 85), ("NEXT", 108)):
        sk.blit(c, name, x, 88)
    sk.blit(c, "EJECT", 136, 89)
    sk.blit(c, "SHUFFLE_ON", 164, 89)
    sk.blit(c, "REPEAT", 210, 89)
    return c


def render_eq(sk, gains=(0, 3, 6, 4, 0, -2, -4, -1, 3, 6), preamp=2):
    c = Image.new("RGBA", (275, 116))
    sk.blit(c, "EQ_BG", 0, 0)
    sk.blit(c, "EQ_TITLE_SELECTED", 0, 0)
    sk.blit(c, "EQ_CLOSE", 264, 3)
    sk.blit(c, "EQ_ON_SELECTED", 14, 18)
    sk.blit(c, "EQ_AUTO", 40, 18)
    sk.blit(c, "EQ_PRESETS", 217, 18)
    sk.blit(c, "EQ_GRAPH_BG", 86, 17)
    sk.blit(c, "EQ_PREAMP_LINE", 86, 26)
    sheet = sk.sheets.get("EQMAIN")

    def slider(x, gain):
        # 28 well frames laid out 14 across x 2 down, on a 15x65 pitch
        frame = round((gain + 12) / 24 * 27)
        col, row = frame % 14, frame // 14
        if sheet:
            sx, sy = 13 + col * 15, 164 + row * 65
            c.paste(sheet.crop((sx, sy, sx + 14, sy + 63)), (x, 38))
        # thumb travels 63 - 11 = 52px, inverted (max gain at the top)
        ty = 38 + round((1 - (gain + 12) / 24) * 52)
        sk.blit(c, "EQ_THUMB", x + 1, ty)

    slider(21, preamp)
    for i, g in enumerate(gains):
        slider(78 + i * 18, g)
    return c


def render_playlist(sk, tracks, w=275, h=232):
    c = Image.new("RGBA", (w, h))
    sk.blit(c, "PL_TOP_LEFT", 0, 0)
    x = 25
    while x < w - 25:
        sk.blit(c, "PL_TOP_TILE", x, 0)
        x += 25
    sk.blit(c, "PL_TOP_RIGHT", w - 25, 0)
    sk.blit(c, "PL_TITLE", (w - 100) // 2, 0)
    y = 20
    while y < h - 38:
        sk.blit(c, "PL_LEFT_TILE", 0, y)
        sk.blit(c, "PL_RIGHT_TILE", w - 20, y)
        y += 29
    sk.blit(c, "PL_BOTTOM_LEFT", 0, h - 38)
    x = 125
    while x < w - 150:
        sk.blit(c, "PL_BOTTOM_TILE", x, h - 38)
        x += 25
    sk.blit(c, "PL_BOTTOM_RIGHT", w - 150, h - 38)
    sk.blit(c, "PL_SCROLL_HANDLE", w - 15, 20)

    def rgb(s):
        s = s.lstrip("#")
        return tuple(int(s[i:i + 2], 16) for i in (0, 2, 4))

    normal = rgb(sk.pledit.get("normal", "#00FF00"))
    current = rgb(sk.pledit.get("current", "#FFFFFF"))
    bg = rgb(sk.pledit.get("normalbg", "#000000"))
    d = ImageDraw.Draw(c)
    d.rectangle([12, 20, w - 21, h - 39], fill=bg)
    try:
        font = ImageFont.truetype("arial.ttf", 9)
    except OSError:
        font = ImageFont.load_default()
    for i, (t, dur) in enumerate(tracks):
        ty = 23 + i * 13
        if ty > h - 45:
            break
        col = current if i == 0 else normal
        d.text((14, ty), "%d. %s" % (i + 1, t), fill=col, font=font)
        d.text((w - 24, ty), dur, fill=col, font=font, anchor="ra")
    return c


def main():
    src = sys.argv[1] if len(sys.argv) > 1 else "../../assets/skins/base-2.91.wsz"
    out = sys.argv[2] if len(sys.argv) > 2 else "../screenshots"
    os.makedirs(out, exist_ok=True)
    sk = Skin(src)
    stem = os.path.splitext(os.path.basename(src))[0]
    tracks = [("DJ Mike Llama - Llama Whippin' Intro", "0:05"),
              ("Diablo Swing Orchestra - Heroines", "5:22"),
              ("Eclectek - We Are Going To Eclecfunk Your Ass", "3:10"),
              ("Auto-Pilot - Seventeen", "3:34")]
    main_win, eq, pl = render_main(sk), render_eq(sk), render_playlist(sk, tracks)
    stack = Image.new("RGBA", (275, 116 + 116 + 232))
    stack.paste(main_win, (0, 0))
    stack.paste(eq, (0, 116))
    stack.paste(pl, (0, 232))
    for name, img in (("main", main_win), ("equalizer", eq),
                      ("playlist", pl), ("stack", stack)):
        img.save("%s/%s-%s.png" % (out, stem, name))
        img.resize((img.width * 4, img.height * 4), Image.NEAREST).save(
            "%s/%s-%s@4x.png" % (out, stem, name))
    print("wrote reference renders for %s -> %s" % (stem, out))


if __name__ == "__main__":
    main()

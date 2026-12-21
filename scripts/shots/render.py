import re
import sys
import unicodedata
from pathlib import Path

from fontTools.ttLib import TTFont
from PIL import Image, ImageDraw, ImageFont

SIZE = 26
FG = (0xCE, 0xCD, 0xC3)
BG = (0x10, 0x0F, 0x0F)
PALETTE = [
    (0x10, 0x0F, 0x0F), (0xD1, 0x4D, 0x41), (0x87, 0x9A, 0x39), (0xD0, 0xA2, 0x15),
    (0x43, 0x85, 0xBE), (0xCE, 0x5D, 0x97), (0x3A, 0xA9, 0x9F), (0xCE, 0xCD, 0xC3),
    (0x57, 0x56, 0x53), (0xD1, 0x4D, 0x41), (0x87, 0x9A, 0x39), (0xD0, 0xA2, 0x15),
    (0x43, 0x85, 0xBE), (0xCE, 0x5D, 0x97), (0x3A, 0xA9, 0x9F), (0xCE, 0xCD, 0xC3),
]

home = Path.home()
FACES = {
    False: home / "Library/Fonts/BerkeleyMono-Regular.otf",
    True: home / "Library/Fonts/BerkeleyMono-Bold.otf",
}
FALLBACK = [
    Path("/System/Library/Fonts/Menlo.ttc"),
    home / "Library/Fonts/JetBrainsMonoNLNerdFont-Regular.ttf",
    Path("/System/Library/Fonts/Apple Symbols.ttf"),
    Path("/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
]


def cmap(path):
    font = TTFont(path, fontNumber=0, lazy=True)
    return set(font.getBestCmap() or {})


FONTS = {bold: ImageFont.truetype(str(p), SIZE) for bold, p in FACES.items()}
COVERED = cmap(FACES[False])
FALLBACKS = [(ImageFont.truetype(str(p), SIZE), cmap(p)) for p in FALLBACK if p.exists()]
ASCENT, DESCENT = FONTS[False].getmetrics()
CW = round(FONTS[False].getlength("M"))
CH = ASCENT + DESCENT


def font_for(ch, bold):
    if ord(ch) in COVERED:
        return FONTS[bold]
    for font, covered in FALLBACKS:
        if ord(ch) in covered:
            return font
    return FONTS[bold]


def color(params, i):
    mode = params[i + 1] if i + 1 < len(params) else None
    if mode == 2:
        return tuple(params[i + 2:i + 5]), i + 5
    if mode == 5:
        n = params[i + 2]
        if n < 16:
            return PALETTE[n], i + 3
        if n < 232:
            n -= 16
            steps = [0, 95, 135, 175, 215, 255]
            return (steps[n // 36], steps[n // 6 % 6], steps[n % 6]), i + 3
        v = 8 + (n - 232) * 10
        return (v, v, v), i + 3
    return None, i + 1


SGR = re.compile(r"\x1b\[([0-9;:]*)m")


def parse(text, cols, rows):
    grid = [[(" ", FG, BG, False, 1) for _ in range(cols)] for _ in range(rows)]
    for y, line in enumerate(text.split("\n")[:rows]):
        fg, bg, bold, rev = FG, BG, False, False
        x, pos = 0, 0
        while pos < len(line) and x < cols:
            m = SGR.match(line, pos)
            if m:
                params = [int(p) if p else 0 for p in m.group(1).replace(":", ";").split(";")]
                i = 0
                while i < len(params):
                    p = params[i]
                    if p == 0:
                        fg, bg, bold, rev = FG, BG, False, False
                    elif p == 1:
                        bold = True
                    elif p == 22:
                        bold = False
                    elif p == 7:
                        rev = True
                    elif p == 27:
                        rev = False
                    elif p == 39:
                        fg = FG
                    elif p == 49:
                        bg = BG
                    elif 30 <= p <= 37:
                        fg = PALETTE[p - 30]
                    elif 90 <= p <= 97:
                        fg = PALETTE[p - 82]
                    elif 40 <= p <= 47:
                        bg = PALETTE[p - 40]
                    elif 100 <= p <= 107:
                        bg = PALETTE[p - 92]
                    elif p in (38, 48):
                        c, i = color(params, i)
                        if c:
                            if p == 38:
                                fg = c
                            else:
                                bg = c
                        continue
                    i += 1
                pos = m.end()
                continue
            ch = line[pos]
            pos += 1
            if ch == "\x1b":
                continue
            width = 2 if unicodedata.east_asian_width(ch) in "WF" else 1
            f, b = (bg, fg) if rev else (fg, bg)
            grid[y][x] = (ch, f, b, bold, width)
            for k in range(1, width):
                if x + k < cols:
                    grid[y][x + k] = ("", f, b, bold, 0)
            x += width
        for rest in range(x, cols):
            grid[y][rest] = (" ", fg, bg, bold, 1)
    return grid


LIGHT, HEAVY = 2, 4
BOX = {
    "─": "lr", "━": "LR", "│": "ud", "┃": "UD",
    "┌": "rd", "┐": "ld", "└": "ru", "┘": "lu",
    "├": "udr", "┤": "udl", "┬": "lrd", "┴": "lru", "┼": "lrud",
}
ROUND = {"╭": "rd", "╮": "ld", "╰": "ru", "╯": "lu"}


def box(draw, ch, x, y, fg):
    cx, cy = x + CW // 2, y + CH // 2
    for d in BOX.get(ch) or ROUND[ch]:
        t = HEAVY if d.isupper() else LIGHT
        d = d.lower()
        if d == "l":
            draw.rectangle([x, cy - t // 2, cx + t // 2 - 1, cy + (t + 1) // 2 - 1], fill=fg)
        elif d == "r":
            draw.rectangle([cx - t // 2, cy - t // 2, x + CW - 1, cy + (t + 1) // 2 - 1], fill=fg)
        elif d == "u":
            draw.rectangle([cx - t // 2, y, cx + (t + 1) // 2 - 1, cy + t // 2], fill=fg)
        elif d == "d":
            draw.rectangle([cx - t // 2, cy - t // 2, cx + (t + 1) // 2 - 1, y + CH - 1], fill=fg)


BLOCKS = {
    "█": (0, 0, 1, 1), "▀": (0, 0, 1, 0.5), "▄": (0, 0.5, 1, 1),
    "▌": (0, 0, 0.5, 1), "▐": (0.5, 0, 1, 1), "▏": (0, 0, 0.125, 1),
}


def render(grid, out):
    rows, cols = len(grid), len(grid[0])
    img = Image.new("RGB", (cols * CW, rows * CH), BG)
    draw = ImageDraw.Draw(img)
    for y, row in enumerate(grid):
        for x, (_, _, bg, _, _) in enumerate(row):
            if bg != BG:
                draw.rectangle([x * CW, y * CH, (x + 1) * CW - 1, (y + 1) * CH - 1], fill=bg)
    for y, row in enumerate(grid):
        for x, (ch, fg, bg, bold, width) in enumerate(row):
            if width == 0:
                continue
            px, py = x * CW, y * CH
            if ch in BOX or ch in ROUND:
                box(draw, ch, px, py, fg)
            elif ch in BLOCKS:
                l, t, r, b = BLOCKS[ch]
                draw.rectangle([px + l * CW, py + t * CH, px + r * CW - 1, py + b * CH - 1], fill=fg)
            elif ch.strip():
                draw.text((px, py + ASCENT), ch, font=font_for(ch, bold), fill=fg, anchor="ls")
    img.save(out)


def main():
    frames, cols, rows = Path(sys.argv[1]), int(sys.argv[2]), int(sys.argv[3])
    rows_in = [line.split(" ", 1) for line in (frames / "times").read_text().splitlines() if line.strip()]
    unique, last = [], None
    for stamp, path in rows_in:
        text = Path(path).read_text(errors="replace")
        if text != last:
            unique.append([float(stamp), path])
            last = text
    with open(frames / "list", "w") as listing:
        for i, (stamp, path) in enumerate(unique):
            png = f"{path}.png"
            render(parse(Path(path).read_text(errors="replace"), cols, rows), png)
            end = unique[i + 1][0] if i + 1 < len(unique) else stamp + 3
            listing.write(f"file '{png}'\nduration {(end - stamp) / 2:.3f}\n")
        listing.write(f"file '{unique[-1][1]}.png'\n")
    print(f"{len(unique)} frames, {CW}x{CH} cells")


main()

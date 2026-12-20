import struct, sys

# Минимальная валидная ICO: 32x32, 32bpp BMP-картинка внутри
W = H = 32
bpp = 32

# BITMAPINFOHEADER (BI_RGB, height = 2x для ICO)
bih = struct.pack("<IiiHHIIiiII", 40, W, H * 2, 1, bpp, 0, 0, 0, 0, 0, 0)

pixels = b""
# BGRA снизу вверх; залить фиолетовым (#7C5CFF -> BGRA)
for y in range(H):
    for x in range(W):
        # простая "иконка": рамка + буква-пятно
        edge = x in (0, W-1) or y in (0, H-1)
        inner = 8 <= x <= 23 and 8 <= y <= 23
        if edge:
            bgra = (255, 0x5C, 0x7C, 255)  # accent
        elif inner:
            bgra = (255, 255, 255, 255)
        else:
            bgra = (0x1A, 0x15, 0x14, 255)  # bg
        pixels += bytes(bgra)

# AND mask (1bpp): H строк по W/8 байт (выравнивание на 4 байта)
row_bytes = ((W + 31) // 32) * 4
mask = bytes(row_bytes * H)

image = bih + pixels + mask

ico = struct.pack("<HHH", 0, 1, 1)
ico += struct.pack("<BBBBHHII", W % 256, H % 256, 0, 0, 1, bpp, len(image), 22)
ico += image

with open(sys.argv[1], "wb") as f:
    f.write(ico)
print("ok", len(ico))

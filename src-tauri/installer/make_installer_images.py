from pathlib import Path
from PIL import Image, ImageDraw, ImageEnhance, ImageFont, ImageOps

INSTALLER_DIR = Path(__file__).resolve().parent
PROJECT_DIR = INSTALLER_DIR.parents[1]
ROOT_DIR = PROJECT_DIR.parent
LOGO_PATH = PROJECT_DIR / 'src' / 'assets' / 'xdlanchart.jpg'
PHOTO_PATH = ROOT_DIR / 'website' / 'assets' / 'photos' / 'tech.webp'
FONT_BOLD = 'C:/Windows/Fonts/segoeuib.ttf'
FONT_REGULAR = 'C:/Windows/Fonts/segoeui.ttf'
GREEN = (27, 217, 106)
WHITE = (244, 246, 248)
MUTED = (190, 202, 212)


def font(size, bold=True):
    return ImageFont.truetype(FONT_BOLD if bold else FONT_REGULAR, size)


def rounded_logo(size, radius):
    logo = ImageOps.fit(Image.open(LOGO_PATH).convert('RGB'), (size, size), method=Image.Resampling.LANCZOS)
    mask = Image.new('L', (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, size - 1, size - 1), radius=radius, fill=255)
    result = Image.new('RGBA', (size, size), (0, 0, 0, 0))
    result.paste(logo, (0, 0), mask)
    return result


def centered_text(draw, y, text, text_font, fill, width):
    box = draw.textbbox((0, 0), text, font=text_font)
    x = (width - (box[2] - box[0])) // 2 - box[0]
    draw.text((x, y), text, font=text_font, fill=fill)


def make_sidebar():
    width, height = 164, 314
    image = ImageOps.fit(Image.open(PHOTO_PATH).convert('RGB'), (width, height), method=Image.Resampling.LANCZOS)
    image = ImageEnhance.Brightness(image).enhance(0.72)
    overlay = Image.new('RGBA', (width, height), (0, 0, 0, 0))
    pixels = overlay.load()
    for y in range(height):
        top_alpha = max(0, int(150 * (1 - y / 150)))
        bottom_alpha = max(0, int(190 * ((y - 185) / 129))) if y > 185 else 0
        alpha = min(205, max(top_alpha, bottom_alpha))
        for x in range(width):
            pixels[x, y] = (5, 10, 9, alpha)
    image = Image.alpha_composite(image.convert('RGBA'), overlay)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, 0, 4, height), fill=GREEN)
    logo = rounded_logo(74, 18)
    image.alpha_composite(logo, ((width - 74) // 2, 30))
    draw = ImageDraw.Draw(image)
    centered_text(draw, 118, 'xdlauncher', font(20), WHITE, width)
    centered_text(draw, 146, 'x Modrinth', font(14), GREEN, width)
    draw.rounded_rectangle((52, 178, 112, 181), radius=2, fill=GREEN)
    centered_text(draw, 238, 'Minecraft launcher', font(11, False), MUTED, width)
    centered_text(draw, 266, 'версия 1.0.5', font(12), WHITE, width)
    image.convert('RGB').save(INSTALLER_DIR / 'sidebar.bmp', format='BMP')


def make_header(filename, subtitle):
    width, height = 150, 57
    image = ImageOps.fit(Image.open(PHOTO_PATH).convert('RGB'), (width, height), method=Image.Resampling.LANCZOS)
    image = ImageEnhance.Brightness(image).enhance(0.42)
    overlay = Image.new('RGBA', (width, height), (8, 12, 11, 150))
    image = Image.alpha_composite(image.convert('RGBA'), overlay)
    draw = ImageDraw.Draw(image)
    draw.rectangle((0, height - 3, width, height), fill=GREEN)
    logo = rounded_logo(38, 9)
    image.alpha_composite(logo, (9, 8))
    draw = ImageDraw.Draw(image)
    draw.text((55, 8), 'xdlauncher', font=font(14), fill=WHITE)
    draw.text((55, 31), subtitle, font=font(9, False), fill=GREEN)
    image.convert('RGB').save(INSTALLER_DIR / filename, format='BMP')


make_sidebar()
make_header('header.bmp', 'setup 1.0.5')
make_header('uninstaller-header.bmp', 'удаление')
for name in ('sidebar.bmp', 'header.bmp', 'uninstaller-header.bmp'):
    path = INSTALLER_DIR / name
    with Image.open(path) as image:
        print(path, image.size, image.mode, path.stat().st_size)

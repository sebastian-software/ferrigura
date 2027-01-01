"""Verify the font files and their shaping before creating the distribution archive."""

from io import BytesIO
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

import uharfbuzz as hb
from fontTools.pens.areaPen import AreaPen
from fontTools.ttLib import TTFont

from build import STYLES
from sources import FIXTURES, HERE


BUILD = HERE / "build"
SAMPLE = "PDFExport AVATAR Größe prüfen Άνοιγμα Φ ξ Việt Nam 01"


def shape(font, text, **features):
    buffer = hb.Buffer()
    buffer.add_str(text)
    buffer.guess_segment_properties()
    hb.shape(font, buffer, features)
    if any(not info.codepoint for info in buffer.glyph_infos):
        raise ValueError(f"Missing glyph in {text!r}")
    return [p.x_advance for p in buffer.glyph_positions]


def verify_file(path, coverage, weight=None):
    font = TTFont(path, recalcTimestamp=False)
    if not coverage.issubset(font.getBestCmap()):
        raise ValueError(f"{path}: lost characters from Lexica Regular")
    if font["name"].getBestFamilyName() != "Ferrigura Sans":
        raise ValueError(f"{path}: unexpected family name")
    if "SIL Open Font License" not in (font["name"].getDebugName(13) or ""):
        raise ValueError(f"{path}: missing license notice")
    if weight is None:
        axes = [(a.axisTag, a.minValue, a.defaultValue, a.maxValue) for a in font["fvar"].axes]
        if axes != [("wght", 400, 400, 700)]:
            raise ValueError(f"{path}: unexpected axes {axes}")
    elif "fvar" in font or font["OS/2"].usWeightClass != weight:
        raise ValueError(f"{path}: expected a static {weight} face")

    # Decode the web font before shaping so both formats use the same HarfBuzz path.
    data = BytesIO()
    font.flavor = None
    font.save(data)
    return hb.Font(hb.Face(data.getvalue()))


def check_shaping(font, label):
    digits = shape(font, "0123456789", tnum=True)
    if len(digits) != 10 or len(set(digits)) != 1:
        raise ValueError(f"{label}: tabular digits have different widths")
    if shape(font, "AV") == shape(font, "AV", kern=False):
        raise ValueError(f"{label}: AV kerning is missing")
    if len(shape(font, "ffi")) != 1:
        raise ValueError(f"{label}: ffi ligature is missing")
    return shape(font, SAMPLE)


def check_outlines(path):
    """Check TrueType winding and catch letters that stay light across the axis."""
    font = TTFont(path)
    previous = {}
    for weight in STYLES:
        glyphs = font.getGlyphSet(location={"wght": weight})
        for code, name in font.getBestCmap().items():
            if chr(code).isspace():
                continue
            pen = AreaPen(glyphs)
            glyphs[name].draw(pen)
            # TrueType outer contours run clockwise. Holes subtract from their area.
            area = -pen.value
            if area <= 0:
                raise ValueError(f"{name} at {weight}: empty or reversed outline")
            if chr(code).isalpha() and area <= previous.get(code, 0):
                raise ValueError(f"{name} at {weight}: letter did not gain weight")
            previous[code] = area


def main():
    coverage = set(TTFont(FIXTURES / "LexicaUltralegible-Regular.ttf").getBestCmap())
    paths = [BUILD / f"FerriguraSans-Variable.{ext}" for ext in ("ttf", "woff2")]
    variable = [verify_file(path, coverage) for path in paths]
    check_outlines(paths[0])
    widths = []
    for weight, style in STYLES.items():
        path = BUILD / f"FerriguraSans-{style}.ttf"
        static = verify_file(path, coverage, weight)
        expected = check_shaping(static, path.name)
        for font in variable:
            font.set_variations({"wght": weight})
            actual = check_shaping(font, f"wght={weight}")
            # A frozen advance can round once more than the live interpolation.
            if any(abs(a - b) > 1 for a, b in zip(actual, expected, strict=True)):
                raise ValueError(f"{style}: variable and static advances differ")
        widths.append(sum(shape(static, "PDFExport")))
        paths.append(path)
    if any(a >= b for a, b in zip(widths, widths[1:])):
        raise ValueError(f"PDFExport widths do not increase with weight: {widths}")

    with ZipFile(BUILD / "FerriguraSans.zip", "w") as archive:
        for path in paths:
            archive.writestr(ZipInfo(path.name), path.read_bytes(), compress_type=ZIP_DEFLATED)
        archive.writestr(ZipInfo("OFL.txt"), (FIXTURES / "OFL-Lexica.txt").read_bytes())
        archive.writestr(ZipInfo("README.md"), (HERE / "README.md").read_bytes())
    print(f"Checked {len(paths)} files and {len(coverage)} code points. Wrote FerriguraSans.zip.")


if __name__ == "__main__":
    main()

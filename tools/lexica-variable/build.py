"""Generate Ferrigura Sans from the upright Lexica Ultralegible 1.0 masters."""

import argparse
from copy import deepcopy
from pathlib import Path

from fontTools.designspaceLib import DesignSpaceDocument
from fontTools.otlLib.builder import buildStatTable
from fontTools.ttLib import TTFont
from fontTools.varLib import build
from fontTools.varLib.instancer import instantiateVariableFont

from greek import greek_bold
from outlines import decompose, draw_pair, read_source
from sources import FIXTURES, HERE, prepare

FAMILY = "Ferrigura Sans"
STYLES = {400: "Regular", 500: "Medium", 575: "575", 600: "SemiBold", 700: "Bold"}
ALIASES = {"CR": "uni000D", "f_i": "fi", "f_l": "fl", "uni00B5": "mu"}


def accented_greek(name, regular, bold):
    # Each missing composite consists of an accent followed by its base.
    glyph = deepcopy(regular["glyf"][name])
    accent, base = glyph.components
    width = bold["hmtx"][base.glyphName][0]
    if name[0].isupper():
        accent.x -= 41
    else:
        delta = width - regular["hmtx"][name][0]
        accent.x += round(delta / 2) - (9 if accent.glyphName == "tonos" else 7)
        if accent.glyphName == "tonos":
            accent.y += 15
    bold["hmtx"][name] = width, 0
    return glyph


def set_names(font, weight):
    style = STYLES[weight]
    postscript = "FerriguraSans-" + style
    legacy = weight in (400, 700)
    names = {
        1: FAMILY if legacy else FAMILY + " " + style,
        2: style if legacy else "Regular",
        3: "1.000;NONE;" + postscript,
        4: FAMILY + " " + style,
        5: "Version 1.000",
        6: postscript,
        10: "An upright variable design based on Lexica Ultralegible.",
        16: FAMILY,
        17: style,
    }
    table = font["name"]
    # Preserve the original license, copyright and designer credits.
    table.names = [n for n in table.names if n.nameID not in (8, 11)]
    for key, text in names.items():
        table.removeNames(nameID=key)
        table.setName(text, key, 3, 1, 0x409)
    font["head"].macStyle = 1 if weight == 700 else 0
    font["OS/2"].usWeightClass = weight
    font["OS/2"].fsSelection = 0x80 | {400: 0x40, 700: 0x20}.get(weight, 0)


def masters(directory):
    regular = TTFont(FIXTURES / "LexicaUltralegible-Regular.ttf", recalcTimestamp=False)
    original = TTFont(FIXTURES / "LexicaUltralegible-Bold.ttf", recalcTimestamp=False)
    original.setGlyphOrder([ALIASES.get(name, name) for name in original.getGlyphOrder()])
    bold = deepcopy(regular)
    # Keep Regular's character map, substitutions and additional Greek
    # glyphs. Reorder Bold coverage tables before merging its mark and kern
    # lookups, leaving Bold-only component references at the end.
    order = regular.getReverseGlyphMap()
    original.reorderGlyphs(sorted(original.getGlyphOrder(), key=lambda n: order.get(n, len(order))))
    bold["GPOS"] = original["GPOS"]
    bold["hmtx"] = original["hmtx"]
    left = read_source(directory / "Regular.sfd", {})
    right = read_source(directory / "Bold.sfd", ALIASES)
    greek_bold(right, bold)
    for name in regular.getGlyphOrder():
        if name == ".null":
            continue
        if name not in right:
            bold["glyf"][name] = accented_greek(name, regular, bold)
            continue
        a, b = regular["glyf"][name], original["glyf"].get(name)
        if (
            a.isComposite() and b and b.isComposite()
            and a.getComponentNames(regular["glyf"]) == b.getComponentNames(original["glyf"])
        ):
            bold["glyf"][name] = b
        else:
            regular["glyf"][name], bold["glyf"][name] = draw_pair(
                name, decompose(left, name), decompose(right, name)
            )
    for font, weight in [(regular, 400), (bold, 700)]:
        set_names(font, weight)
        for name in font.getGlyphOrder():
            glyph = font["glyf"][name]
            glyph.recalcBounds(font["glyf"])
            font["hmtx"][name] = font["hmtx"][name][0], glyph.xMin
        yield font


def generate(directory, output):
    prepare(directory)
    ds = DesignSpaceDocument()
    ds.addAxisDescriptor(name="Weight", tag="wght", minimum=400, default=400, maximum=700)
    for font, weight in zip(masters(directory), (400, 700)):
        style = STYLES[weight]
        ds.addSourceDescriptor(font=font, familyName=FAMILY, styleName=style, location={"Weight": weight}, name=style)
    values = []
    for weight, style in STYLES.items():
        ds.addInstanceDescriptor(familyName=FAMILY, styleName=style, location={"Weight": weight})
        values.append(dict(value=weight, name=style, flags=2 if weight == 400 else 0))
    variable = build(ds)[0]
    buildStatTable(variable, [dict(tag="wght", name="Weight", values=values)])
    output.mkdir(parents=True, exist_ok=True)
    variable.recalcTimestamp = False
    variable.save(output / "FerriguraSans-Variable.ttf")
    for weight, style in STYLES.items():
        instance = instantiateVariableFont(variable, {"wght": weight})
        set_names(instance, weight)
        instance.save(output / f"FerriguraSans-{style}.ttf")
    variable.flavor = "woff2"
    variable.save(output / "FerriguraSans-Variable.woff2")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sources", type=Path, default=HERE / "build/sources")
    parser.add_argument("--output", type=Path, default=HERE / "build")
    options = parser.parse_args()
    generate(options.sources, options.output)

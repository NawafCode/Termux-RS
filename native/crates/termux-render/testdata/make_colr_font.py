#!/usr/bin/env python3
"""Makes TestColorEmoji.ttf, a small COLR version 1 font for the tests of `colr.rs`.

Needs fontTools. Run it from any folder: python3 make_colr_font.py
"""
from pathlib import Path

from fontTools.colorLib.builder import buildCOLR, buildCPAL
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib.tables import otTables as ot

F = ot.PaintFormat
RED, GREEN, BLUE, HALF_RED = range(4)
PALETTE = [(1, 0, 0, 1), (0, 1, 0, 1), (0, 0, 1, 1), (1, 0, 0, 0.5)]


def rect(x0, y0, x1, y1):
    pen = TTGlyphPen(None)
    pen.moveTo((x0, y0))
    pen.lineTo((x0, y1))
    pen.lineTo((x1, y1))
    pen.lineTo((x1, y0))
    pen.closePath()
    return pen.glyph()


def solid(color, alpha=1.0):
    return {"Format": F.PaintSolid, "PaletteIndex": color, "Alpha": alpha}


def glyph(name, paint):
    return {"Format": F.PaintGlyph, "Glyph": name, "Paint": paint}


def line(*stops):
    return {"ColorStop": [{"StopOffset": o, "PaletteIndex": c, "Alpha": 1.0} for o, c in stops],
            "Extend": "pad"}


def layers(*paints):
    return {"Format": F.PaintColrLayers, "Layers": list(paints)}


shapes = {
    ".notdef": rect(0, 0, 10, 10),
    "square": rect(0, 0, 1000, 1000),
    "lower": rect(0, 0, 1000, 500),
    "left": rect(0, 0, 500, 1000),
}
paints = {
    # The lower half is green and lies over red.
    "A": layers(glyph("square", solid(RED)), glyph("lower", solid(GREEN))),
    # Red at the left to blue at the right.
    "B": glyph("square", {"Format": F.PaintLinearGradient, "ColorLine": line((0, RED), (1, BLUE)),
                          "x0": 0, "y0": 0, "x1": 1000, "y1": 0, "x2": 0, "y2": 1000}),
    # Red in the middle to blue at the edge. The first radius is negative
    # after the stops are made to start at 0.
    "C": glyph("square", {"Format": F.PaintRadialGradient, "ColorLine": line((-1, RED), (0, RED), (1, BLUE)),
                          "x0": 500, "y0": 500, "r0": 0, "x1": 500, "y1": 500, "r1": 500}),
    # Counterclockwise from the right: red in the upper half, blue in the lower.
    "D": glyph("square", {"Format": F.PaintSweepGradient,
                          "ColorLine": line((0, RED), (0.5, RED), (0.5, BLUE), (1, BLUE)),
                          "centerX": 500, "centerY": 500, "startAngle": 0, "endAngle": 360}),
    # The lower half, moved up, so that only the upper half has ink.
    "E": {"Format": F.PaintTranslate, "dx": 0, "dy": 500, "Paint": glyph("lower", solid(HALF_RED))},
    # Blue, but only where the left half is.
    "F": {"Format": F.PaintComposite, "CompositeMode": "src_in",
          "SourcePaint": glyph("square", solid(BLUE)), "BackdropPaint": glyph("left", solid(RED))},
    # A clip by a glyph around more than one layer.
    "G": glyph("left", layers(glyph("square", solid(RED)), glyph("lower", solid(GREEN)))),
}
order = list(shapes) + list(paints) + ["H"]
empty = TTGlyphPen(None).glyph()

fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder(order)
fb.setupCharacterMap({0x1F680: "A"} | {ord(name): name for name in order if len(name) == 1})
fb.setupGlyf({name: shapes.get(name, empty) for name in order})
fb.setupHorizontalMetrics({name: (1000, 0) for name in order})
fb.setupHorizontalHeader(ascent=1000, descent=-200)
fb.setupNameTable({"familyName": "Termux COLR Test", "styleName": "Regular"})
fb.setupOS2(sTypoAscender=1000, sTypoDescender=-200)
fb.setupPost()
# G has no clip box, so that the other way to get the size is tested too.
boxes = {name: (0, 0, 1000, 1000) for name in paints if name != "G"}
fb.font["COLR"] = buildCOLR(paints, version=1, glyphMap=fb.font.getReverseGlyphMap(), clipBoxes=boxes)
fb.font["CPAL"] = buildCPAL([PALETTE])
fb.font.recalcTimestamp = False
fb.font["head"].created = fb.font["head"].modified = 0
fb.save(Path(__file__).with_name("TestColorEmoji.ttf"))

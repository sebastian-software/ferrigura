"""Bold master drawings for the missing or unweighted Lexica Greek outlines."""

from fontTools.pens.recordingPen import RecordingPen
from fontTools.svgLib.path import parse_path

from outlines import Source, translate

# Absolute SVG paths in the source font's 1000-unit, y-up coordinate system.
# The path order follows the Regular letterforms. The bowls of δ and σ share
# the inner width of Bold o, and Ψ and Φ use the 158-unit stem of capital I.
BOWL = """
    M179 248 C179 156 217 106 287 106 C357 106 394 156 394 248
    C394 334 357 380 287 380 C216 380 179 334 179 248 Z
"""
DRAWINGS = {
    # U+03A6 is an I in Lexica Bold, without the bowl or either counter.
    "Phi": (716, """
        M185 0 L185 124 L279 124 L279 146
        C117 157 35 223 35 334 C35 445 117 511 279 522
        L279 544 L185 544 L185 668 L531 668 L531 544 L437 544 L437 522
        C599 511 681 445 681 334 C681 223 599 157 437 146
        L437 124 L531 124 L531 0 Z
        M279 433 C220 422 193 392 193 334 C193 276 220 246 279 235 Z
        M437 433 L437 235 C496 246 523 276 523 334 C523 392 496 422 437 433 Z
    """),
    "Psi": (760, """
        M301 668 L459 668 L459 304 C536 317 558 360 558 469 L558 668
        L716 668 L716 462 C716 254 645 184 459 172 L459 0 L301 0 L301 172
        C115 184 44 254 44 462 L44 668 L202 668 L202 469
        C202 360 224 317 301 304 Z
    """),
    "delta": (573, """
        M549 248 C549 91 446 -12 287 -12 C127 -12 24 91 24 248
        C24 372 89 461 195 485 L114 550 L114 668 L458 668 L458 550
        L282 550 L444 436 C512 389 549 328 549 248 Z
    """ + BOWL),
    "epsilon": (476, """
        M24 139 C24 198 55 237 106 256 C60 276 34 314 34 363
        C34 451 115 510 232 510 C340 510 417 474 450 409 L343 350
        C327 382 291 404 245 404 C203 404 179 386 179 355
        C179 323 205 304 257 304 L310 304 L310 210 L254 210
        C194 210 172 192 172 155 C172 119 201 96 246 96
        C298 96 329 116 347 154 L459 94
        C424 24 340 -12 231 -12 C105 -12 24 48 24 139 Z
    """),
    "sigma1": (514, """
        M304 101 C418 66 459 17 459 -51 L459 -147 L334 -125 L334 -85
        C334 -40 315 -25 249 -12 C96 18 24 94 24 245
        C24 406 125 510 287 510 C383 510 460 459 493 377
        L369 331 C353 370 324 392 285 392 C219 392 179 340 179 250
        C179 163 212 129 304 101 Z
    """),
    "sigma": (615, """
        M549 248 C549 91 446 -12 287 -12 C127 -12 24 91 24 248
        C24 402 125 496 287 496 L602 496 L602 380 L508 380
        C536 342 549 298 549 248 Z
    """ + BOWL),
    "tau": (408, """
        M13 380 L13 496 L395 496 L395 380 L270 380 L270 165
        C270 123 280 106 322 106 L364 106 L364 0 L283 0
        C157 0 118 36 118 153 L118 380 Z
    """),
    "phi": (652, """
        M88 433 L198 349 C183 322 176 289 176 249
        C176 180 201 129 254 110 L254 503 C276 508 301 510 326 510
        C513 510 628 409 628 249 C628 105 541 10 398 -7
        L398 -161 L254 -161 L254 -7 C112 10 24 104 24 249
        C24 325 47 387 88 433 Z
        M398 110 C450 129 476 180 476 249 C476 321 450 369 398 388 Z
    """),
    "psi": (736, """
        M292 668 L444 668 L444 114 C515 129 534 167 534 272 L534 496
        L686 496 L686 263 C686 74 620 3 444 -10 L444 -161 L292 -161 L292 -10
        C116 3 50 74 50 263 L50 496 L202 496 L202 272
        C202 167 221 129 292 114 Z
    """),
    "omega": (797, """
        M567 -12 C486 -12 428 25 398 93 C369 25 311 -12 230 -12
        C101 -12 32 75 32 221 C32 328 46 411 87 504 L238 487
        C195 405 182 328 182 222 C182 146 202 106 248 106
        C301 106 330 155 330 284 L466 284 C466 155 495 106 548 106
        C594 106 615 146 615 222 C615 328 602 405 559 487 L710 504
        C751 411 765 328 765 221 C765 75 696 -12 567 -12 Z
    """),
    "tonos": (118, """
        M62 678 C94 678 118 654 118 622 C118 610 115 599 110 587
        L75 495 L0 495 C3 513 7 604 10 626 C14 657 34 678 62 678 Z
    """),
}


def greek_bold(sources, font):
    for name, (width, path) in DRAWINGS.items():
        pen = RecordingPen()
        parse_path(path, pen)
        contours = []
        for operation, pts in pen.value:
            if operation == "moveTo":
                contours.append([])
            elif operation in ("lineTo", "curveTo"):
                contours[-1].append(tuple(complex(*p) for p in pts))
        sources[name] = Source(contours, [])
        font["hmtx"][name] = width, 0

    # Open e (ɛ) is a shifted copy of ε in both masters. Preserve the same
    # reflection and inset as Regular for reversed open e (ɜ).
    epsilon = sources["epsilon"].contours[0]
    width = font["hmtx"]["epsilon"][0]
    reflected = [[width - 8 - p.conjugate() for p in segment] for segment in epsilon]
    reversed_e = [tuple(reversed(s[:-1])) + (reflected[i-1][-1],)
                  for i, s in reversed(list(enumerate(reflected)))]
    sources["uni025C"] = Source([reversed_e], [])
    for name in ("uni025B", "uni025C"):
        font["hmtx"][name] = width - 8, 0

    accent = translate(sources["tonos"].contours[0], 108+236j)
    sources["dieresistonos"] = Source([accent], [("dieresis", -59)])
    font["hmtx"]["dieresistonos"] = (334, 0)

    # Keep combining-mark anchors centered on the wider Bold drawings.
    anchors = {
        "Phi": (358, 358, 437),
        "Psi": (380, 380, 459),
        "epsilon": (232, 275, 370),
        "sigma1": (287, 274, None),
        "psi": (368, 368, 444),
        "omega": (398, 457, None),
        "uni025B": (224, 267, 362),
    }
    marks = font["GPOS"].table.LookupList.Lookup[1].SubTable[0]
    for name, record in zip(marks.BaseCoverage.glyphs, marks.BaseArray.BaseRecord):
        if name in anchors:
            for anchor, x in zip(record.BaseAnchor, anchors[name], strict=True):
                if anchor is not None:
                    anchor.XCoordinate = x

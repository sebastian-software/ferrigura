"""Read the pinned Lexica cubic outlines and pair their contours for interpolation."""

from dataclasses import dataclass
from itertools import permutations
import re

from fontTools.pens.cu2quPen import Cu2QuMultiPen
from fontTools.pens.ttGlyphPen import TTGlyphPen


# A segment ends at its last point. Its initial point belongs to the preceding
# segment, including at the seam. This lets us rotate closed contours freely.
Segment = tuple[complex, ...]
Contour = list[Segment]


@dataclass
class Source:
    contours: list[Contour]
    references: list[tuple[str, complex]]


def read_source(path, aliases):
    blocks = path.read_text(encoding="utf-8").split("\nStartChar: ")[1:]
    names = {}
    for block in blocks:
        name, encoding, *_ = block.splitlines()
        names[int(encoding.split()[-1])] = aliases.get(name, name)
    sources = {}
    for block, name in zip(blocks, names.values(), strict=True):
        contours = []
        data = block.partition("\nSplineSet\n")[2].partition("EndSplineSet")[0]
        # The endash and dong outlines include redundant Spiro editor handles.
        data = re.sub(r"  Spiro.*?EndSpiro", "", data, flags=re.DOTALL)
        for line in data.splitlines():
            if not line.strip():
                continue
            *points, op, _ = line.split()
            pts = tuple(complex(float(x), float(y)) for x, y in zip(points[::2], points[1::2]))
            if op == "m":
                contours.append([pts])
            elif op in ("l", "c"):
                contours[-1].append(pts)
            else:
                raise ValueError(f"{name}: unknown FontForge operation {op}")
        for contour in contours:
            if contour[0][-1] != contour[-1][-1]:
                raise ValueError(f"{name}: open contour")
            contour.pop(0)
        refs = []
        for ref in re.findall(r"^Refer: (.+)$", block, re.M):
            index, _, _, *matrix, x, y, _ = ref.split()
            # The only nontranslation is the inverted comma on uni0123.
            # That glyph remains a TrueType composite in both masters.
            if matrix != ["1", "0", "0", "1"] and name != "uni0123":
                raise ValueError(f"{name}: unsupported component matrix")
            refs.append((names[int(index)], complex(float(x), float(y))))
        sources[name] = Source([c for c in contours if c], refs)
    return sources


def translate(contour, delta):
    return [tuple(p + delta for p in segment) for segment in contour]


def decompose(sources, name):
    """Expand only mixed and incompatible references. Keep normal composites."""
    glyph = sources[name]
    return glyph.contours + [
        translate(contour, delta)
        for ref, delta in glyph.references
        for contour in decompose(sources, ref)
    ]


def center(contour):
    points = [p for segment in contour for p in segment]
    xs = [p.real for p in points]
    ys = [p.imag for p in points]
    return complex(min(xs) + max(xs), min(ys) + max(ys)) / 2


def area(c):
    points = [p for segment in c for p in segment]
    return sum((p.conjugate() * q).imag for p, q in zip(points, points[1:] + points[:1]))


def match_contours(a, b):
    # Match the dots and counters independently of the editor's contour order.
    if len(a) != len(b):
        raise ValueError(f"Different contour counts: {len(a)}, {len(b)}")
    if len(a) < 2:
        return b
    def distance(c, d):
        if area(c) * area(d) < 0:
            return float("inf")  # Do not pair a counter with its outline.
        size = abs(abs(area(c)) ** 0.5 - abs(area(d)) ** 0.5)
        return abs(center(c) - center(d)) + size

    # These pinned sources have at most seven contours per simple glyph.
    costs = [[distance(c, d) for d in b] for c in a]
    order = min(permutations(range(len(a))), key=lambda p: sum(row[j] for row, j in zip(costs, p)))
    return [b[i] for i in order]


# Extra knots needed by one master. Key on the Regular contour's size since
# several letters have two counters. Each item splits an original segment
# (1-based, in SFD order) at a fraction of its length or Bézier parameter.
# These splits leave the endpoints unchanged, including at the short joins of
# r, a and ß. Where both contours need knots, add them before rotating either.
SPLITS = {
    ("nine", 9): ([(2, .4)], [(5, .15), (3, .65)]),
    ("J", 9): ([], [(4, .035)]),
    ("a", 13): ([], [(4, .04)]),
    ("r", 9): ([(4, .92)], []),
    ("ordfeminine", 13): ([(10, .05)], []),
    ("acute", 5): ([(1, .7)], []),
    ("acutecomb", 5): ([(1, .7)], []),
    ("onehalf", 11): ([(6, .4)], []),
    ("question", 11): ([(1, .5)], [(3, .55)]),
    ("questiondown", 12): ([], [(3, .55)]),
    ("grave", 5): ([(5, .7)], []),
    ("dollar", 4): ([], [(2, .93)]),
    ("asciitilde", 8): ([(3, .94), (7, .94)], []),
    ("sterling", 25): ([(14, .55)], []),
    ("germandbls", 19): ([(4, .5)], []),
    ("integral", 15): ([(8, .97), (15, .97)], [(6, .5)]),
    ("oslash", 4): ([(1, .5)], []),
    ("ae", 4): ([(4, .04)], []),
    ("Ccedilla", 23): ([(20, .99)], []),
    ("Aogonek", 16): ([], [(12, .02)]),
    ("aogonek", 4): ([(2, .45)], []),
    ("aogonek", 19): ([], [(8, .04)]),
    ("eogonek", 16): ([(14, .65)], [(13, .94)]),
    ("uogonek", 19): ([], [(5, .5)]),
    ("Euro", 24): ([(18, .5)], []),
    ("mu", 19): ([(18, .4)], [(13, .7)]),
    ("Eng", 16): ([], [(11, .95)]),
    ("lambda", 15): ([], [(5, .75)]),
    ("xi", 19): ([(10, .94), (12, .06)], []),
}


def split_segments(contour, splits):
    result = contour.copy()
    for index, t in sorted(splits, reverse=True):
        # De Casteljau subdivision works for lines and cubic curves alike.
        row = (result[index - 2][-1], *result[index - 1])
        left, right = [], []
        while len(row) > 1:
            right.append(row[-1])
            row = tuple(a + (b - a) * t for a, b in zip(row, row[1:]))
            left.append(row[0])
        result[index - 1:index] = [tuple(left), tuple(reversed(right))]
    return result


def align(name, a, b):
    if area(a) * area(b) < 0:
        raise ValueError(f"{name}: mismatched winding")
    left, right = SPLITS.get((name, len(a)), ([], []))
    if name == "oslash" and len(a) == len(b):
        left = []
    a, b = split_segments(a, left), split_segments(b, right)
    if len(a) != len(b):
        raise ValueError(f"{name}: mismatched knots")
    offset = center(a) - center(b)

    def score(i):
        return sum(abs(sa[-1] - b[(j + i) % len(b)][-1] - offset) ** 2 for j, sa in enumerate(a))

    i = min(range(len(b)), key=score)
    return a, b[i:] + b[:i]


def cubic(start, segment):
    if len(segment) == 3:
        return segment
    end = segment[-1]
    return (2 * start + end) / 3, (start + 2 * end) / 3, end


def coordinates(points):
    return tuple((p.real, p.imag) for p in points)


def draw_pair(name, a, b):
    pens = TTGlyphPen(None), TTGlyphPen(None)
    shared = Cu2QuMultiPen(pens, max_err=0.5)
    for left, right in zip(a, match_contours(a, b)):
        left, right = align(name, left, right)
        x, y = left[-1][-1], right[-1][-1]
        shared.moveTo([coordinates((x,)), coordinates((y,))])
        for sx, sy in zip(left, right):
            if len(sx) == len(sy) == 1:
                shared.lineTo([coordinates(sx), coordinates(sy)])
            else:
                shared.curveTo([coordinates(cubic(x, sx)), coordinates(cubic(y, sy))])
            x, y = sx[-1], sy[-1]
        shared.closePath()
    return [pen.glyph() for pen in pens]

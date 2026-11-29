// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/nodeshape/policy.go and internal/labeling/model.go.

use crate::node_shape::D2ShapeKind;

const OUT_TOP_LEFT: u32 = 1 << 1;
const OUT_TOP_CENTER: u32 = 1 << 2;
const OUT_TOP_RIGHT: u32 = 1 << 3;
const OUT_LEFT_TOP: u32 = 1 << 4;
const OUT_LEFT_MIDDLE: u32 = 1 << 5;
const OUT_LEFT_BOTTOM: u32 = 1 << 6;
const OUT_RIGHT_TOP: u32 = 1 << 7;
const OUT_RIGHT_MIDDLE: u32 = 1 << 8;
const OUT_RIGHT_BOTTOM: u32 = 1 << 9;
const OUT_BOTTOM_LEFT: u32 = 1 << 10;
const OUT_BOTTOM_CENTER: u32 = 1 << 11;
const OUT_BOTTOM_RIGHT: u32 = 1 << 12;
const IN_TOP_LEFT: u32 = 1 << 13;
const IN_TOP_CENTER: u32 = 1 << 14;
const IN_TOP_RIGHT: u32 = 1 << 15;
const IN_MIDDLE_LEFT: u32 = 1 << 16;
const IN_MIDDLE_CENTER: u32 = 1 << 17;
const IN_MIDDLE_RIGHT: u32 = 1 << 18;
const IN_BOTTOM_LEFT: u32 = 1 << 19;
const IN_BOTTOM_CENTER: u32 = 1 << 20;
const IN_BOTTOM_RIGHT: u32 = 1 << 21;
const IN_CORNERS: u32 = IN_TOP_LEFT | IN_TOP_RIGHT | IN_BOTTOM_LEFT | IN_BOTTOM_RIGHT;
const OUT_CORNERS: u32 = OUT_TOP_LEFT
    | OUT_TOP_RIGHT
    | OUT_LEFT_TOP
    | OUT_RIGHT_TOP
    | OUT_BOTTOM_LEFT
    | OUT_BOTTOM_RIGHT
    | OUT_LEFT_BOTTOM
    | OUT_RIGHT_BOTTOM;

const SQUARE_LABELS: [u32; 4] = [
    OUT_TOP_CENTER
        | IN_TOP_CENTER
        | IN_MIDDLE_CENTER
        | IN_BOTTOM_CENTER
        | OUT_BOTTOM_CENTER
        | IN_CORNERS,
    IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | OUT_TOP_LEFT
        | OUT_TOP_RIGHT
        | OUT_BOTTOM_LEFT
        | OUT_BOTTOM_RIGHT,
    OUT_LEFT_TOP
        | OUT_RIGHT_TOP
        | OUT_LEFT_MIDDLE
        | OUT_RIGHT_MIDDLE
        | OUT_LEFT_BOTTOM
        | OUT_RIGHT_BOTTOM,
    0,
];
const ROUND_LABELS: [u32; 4] = [
    OUT_TOP_CENTER | IN_MIDDLE_CENTER | OUT_BOTTOM_CENTER,
    IN_BOTTOM_CENTER | IN_TOP_CENTER | IN_MIDDLE_LEFT | IN_MIDDLE_RIGHT,
    IN_CORNERS | OUT_LEFT_MIDDLE | OUT_RIGHT_MIDDLE,
    OUT_CORNERS,
];
const OVAL_LABELS: [u32; 4] = [
    OUT_TOP_CENTER | IN_MIDDLE_CENTER | OUT_BOTTOM_CENTER,
    IN_BOTTOM_CENTER | IN_TOP_CENTER | IN_MIDDLE_LEFT | IN_MIDDLE_RIGHT,
    OUT_LEFT_MIDDLE | OUT_RIGHT_MIDDLE,
    OUT_CORNERS | IN_CORNERS,
];
const PAGE_LABELS: [u32; 4] = [
    IN_MIDDLE_CENTER | IN_BOTTOM_CENTER | OUT_BOTTOM_CENTER,
    IN_TOP_LEFT
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | IN_BOTTOM_LEFT
        | IN_BOTTOM_RIGHT
        | OUT_TOP_LEFT
        | OUT_TOP_CENTER
        | OUT_BOTTOM_LEFT
        | OUT_BOTTOM_RIGHT,
    OUT_TOP_RIGHT
        | IN_TOP_CENTER
        | OUT_RIGHT_BOTTOM
        | OUT_RIGHT_MIDDLE
        | OUT_LEFT_TOP
        | OUT_LEFT_MIDDLE
        | OUT_LEFT_BOTTOM,
    IN_TOP_RIGHT | OUT_RIGHT_TOP,
];
const IMAGE_LABELS: [u32; 4] = [
    OUT_BOTTOM_CENTER | OUT_TOP_CENTER,
    OUT_LEFT_MIDDLE | OUT_RIGHT_MIDDLE,
    OUT_CORNERS,
    0,
];
const PARALLELOGRAM_LABELS: [u32; 4] = [
    IN_TOP_LEFT | IN_MIDDLE_CENTER | IN_BOTTOM_RIGHT | OUT_TOP_RIGHT | OUT_BOTTOM_LEFT,
    OUT_TOP_CENTER | IN_TOP_CENTER | IN_BOTTOM_CENTER | OUT_BOTTOM_CENTER,
    OUT_LEFT_MIDDLE
        | OUT_LEFT_BOTTOM
        | OUT_RIGHT_TOP
        | OUT_RIGHT_MIDDLE
        | IN_TOP_RIGHT
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | IN_BOTTOM_LEFT,
    OUT_TOP_LEFT | OUT_LEFT_TOP | OUT_RIGHT_BOTTOM | OUT_BOTTOM_RIGHT,
];
const DOCUMENT_LABELS: [u32; 4] = [
    IN_TOP_LEFT | IN_TOP_CENTER | IN_TOP_RIGHT | IN_MIDDLE_CENTER,
    OUT_TOP_LEFT | OUT_TOP_CENTER | OUT_TOP_RIGHT | IN_MIDDLE_LEFT | IN_MIDDLE_RIGHT,
    OUT_LEFT_TOP
        | OUT_LEFT_MIDDLE
        | OUT_LEFT_BOTTOM
        | OUT_RIGHT_TOP
        | OUT_RIGHT_MIDDLE
        | OUT_RIGHT_BOTTOM
        | IN_BOTTOM_CENTER
        | IN_BOTTOM_LEFT
        | IN_BOTTOM_RIGHT,
    OUT_BOTTOM_LEFT | OUT_BOTTOM_CENTER | OUT_BOTTOM_RIGHT,
];
const CYLINDER_LABELS: [u32; 4] = [
    OUT_TOP_CENTER | IN_MIDDLE_CENTER | OUT_BOTTOM_CENTER,
    IN_TOP_CENTER
        | IN_BOTTOM_CENTER
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | IN_CORNERS
        | OUT_TOP_LEFT
        | OUT_TOP_RIGHT
        | OUT_BOTTOM_LEFT
        | OUT_BOTTOM_RIGHT
        | OUT_LEFT_MIDDLE
        | OUT_RIGHT_MIDDLE,
    OUT_LEFT_TOP | OUT_RIGHT_TOP | OUT_LEFT_BOTTOM | OUT_RIGHT_BOTTOM,
    0,
];
const QUEUE_LABELS: [u32; 4] = [
    OUT_TOP_CENTER | IN_TOP_CENTER | IN_MIDDLE_CENTER | IN_BOTTOM_CENTER | OUT_BOTTOM_CENTER,
    IN_TOP_LEFT | IN_BOTTOM_LEFT | IN_MIDDLE_RIGHT,
    IN_TOP_RIGHT | IN_BOTTOM_RIGHT | OUT_LEFT_MIDDLE | OUT_RIGHT_MIDDLE | IN_MIDDLE_LEFT,
    OUT_CORNERS,
];
const STORED_DATA_LABELS: [u32; 4] = [
    OUT_TOP_CENTER | IN_TOP_CENTER | IN_MIDDLE_CENTER | IN_BOTTOM_CENTER | OUT_BOTTOM_CENTER,
    OUT_TOP_RIGHT
        | OUT_BOTTOM_RIGHT
        | IN_TOP_RIGHT
        | IN_BOTTOM_RIGHT
        | IN_MIDDLE_RIGHT
        | IN_TOP_LEFT
        | IN_BOTTOM_LEFT,
    IN_MIDDLE_LEFT | OUT_LEFT_MIDDLE | OUT_TOP_LEFT | OUT_BOTTOM_LEFT,
    OUT_RIGHT_MIDDLE | OUT_LEFT_TOP | OUT_RIGHT_TOP | OUT_LEFT_BOTTOM | OUT_RIGHT_BOTTOM,
];
const PACKAGE_LABELS: [u32; 4] = [
    IN_MIDDLE_CENTER
        | IN_MIDDLE_LEFT
        | IN_BOTTOM_LEFT
        | IN_BOTTOM_CENTER
        | OUT_BOTTOM_LEFT
        | OUT_BOTTOM_CENTER
        | IN_TOP_LEFT
        | IN_TOP_CENTER
        | IN_TOP_RIGHT,
    OUT_TOP_LEFT | IN_MIDDLE_RIGHT | IN_BOTTOM_RIGHT | OUT_BOTTOM_RIGHT,
    OUT_TOP_CENTER
        | OUT_LEFT_MIDDLE
        | OUT_RIGHT_MIDDLE
        | OUT_LEFT_TOP
        | OUT_LEFT_BOTTOM
        | OUT_RIGHT_BOTTOM,
    OUT_TOP_RIGHT | OUT_RIGHT_TOP,
];
const STEP_LABELS: [u32; 4] = [
    IN_MIDDLE_CENTER,
    IN_TOP_CENTER
        | IN_TOP_RIGHT
        | IN_BOTTOM_RIGHT
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | IN_BOTTOM_CENTER
        | OUT_TOP_LEFT
        | OUT_TOP_CENTER
        | OUT_BOTTOM_LEFT
        | OUT_BOTTOM_CENTER,
    OUT_RIGHT_MIDDLE | OUT_LEFT_TOP | OUT_LEFT_BOTTOM | IN_TOP_LEFT | IN_BOTTOM_LEFT,
    OUT_TOP_RIGHT | OUT_LEFT_MIDDLE | OUT_RIGHT_TOP | OUT_RIGHT_BOTTOM | OUT_BOTTOM_RIGHT,
];
const CALLOUT_LABELS: [u32; 4] = [
    IN_TOP_CENTER
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_CENTER
        | IN_MIDDLE_RIGHT
        | IN_BOTTOM_CENTER
        | IN_CORNERS,
    OUT_TOP_LEFT | OUT_TOP_CENTER | OUT_TOP_RIGHT | OUT_BOTTOM_CENTER,
    OUT_LEFT_TOP | OUT_LEFT_MIDDLE | OUT_RIGHT_TOP | OUT_RIGHT_MIDDLE,
    OUT_LEFT_BOTTOM | OUT_RIGHT_BOTTOM | OUT_BOTTOM_LEFT | OUT_BOTTOM_RIGHT,
];
const CLOUD_LABELS: [u32; 4] = [
    IN_MIDDLE_CENTER | IN_BOTTOM_CENTER | OUT_BOTTOM_CENTER | IN_TOP_CENTER,
    OUT_TOP_CENTER
        | OUT_BOTTOM_LEFT
        | OUT_BOTTOM_RIGHT
        | IN_CORNERS
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT,
    OUT_LEFT_MIDDLE | OUT_RIGHT_MIDDLE | OUT_LEFT_BOTTOM | OUT_RIGHT_BOTTOM,
    OUT_TOP_LEFT | OUT_TOP_RIGHT | OUT_LEFT_TOP | OUT_RIGHT_TOP,
];
const DIAMOND_LABELS: [u32; 4] = [
    IN_MIDDLE_CENTER,
    OUT_TOP_CENTER
        | OUT_BOTTOM_CENTER
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | OUT_LEFT_MIDDLE
        | OUT_RIGHT_MIDDLE
        | IN_BOTTOM_CENTER
        | IN_TOP_CENTER,
    IN_CORNERS,
    OUT_CORNERS,
];
const PERSON_LABELS: [u32; 4] = [
    OUT_BOTTOM_CENTER,
    OUT_TOP_CENTER | OUT_BOTTOM_LEFT | OUT_BOTTOM_RIGHT,
    IN_TOP_CENTER
        | IN_MIDDLE_CENTER
        | IN_BOTTOM_CENTER
        | IN_BOTTOM_LEFT
        | IN_BOTTOM_RIGHT
        | OUT_LEFT_MIDDLE
        | OUT_LEFT_BOTTOM
        | OUT_RIGHT_MIDDLE
        | OUT_RIGHT_BOTTOM,
    IN_TOP_LEFT
        | IN_TOP_RIGHT
        | IN_MIDDLE_LEFT
        | IN_MIDDLE_RIGHT
        | OUT_RIGHT_TOP
        | OUT_LEFT_TOP
        | OUT_TOP_LEFT
        | OUT_TOP_RIGHT,
];
const C4_PERSON_LABELS: [u32; 4] = [
    IN_MIDDLE_CENTER,
    IN_TOP_CENTER | IN_BOTTOM_CENTER,
    IN_CORNERS | IN_MIDDLE_LEFT | IN_MIDDLE_RIGHT,
    OUT_TOP_CENTER | OUT_BOTTOM_CENTER | OUT_CORNERS | OUT_LEFT_MIDDLE | OUT_RIGHT_MIDDLE,
];
const NODE_ORDER: [i8; 21] = [
    17, 14, 20, 16, 18, 13, 15, 19, 21, 2, 11, 5, 8, 1, 3, 10, 12, 4, 6, 7, 9,
];
const CONTAINER_ORDER: [i8; 21] = [
    14, 2, 20, 11, 1, 3, 10, 12, 5, 8, 4, 6, 7, 9, 13, 15, 19, 21, 16, 18, 17,
];

pub(crate) fn label_position_tranches(kind: D2ShapeKind, container: bool) -> [Vec<i8>; 4] {
    let order = if container {
        &CONTAINER_ORDER
    } else {
        &NODE_ORDER
    };
    tiers(kind).map(|set| {
        order
            .iter()
            .copied()
            .filter(|&position| set & (1 << position) != 0)
            .collect()
    })
}

pub(crate) fn label_position_tier(kind: D2ShapeKind, position: i8) -> Option<usize> {
    let bit = 1_u32.checked_shl(u32::try_from(position).ok()?)?;
    tiers(kind).iter().rposition(|&set| set & bit != 0)
}

fn tiers(kind: D2ShapeKind) -> [u32; 4] {
    use D2ShapeKind::*;
    match kind {
        Square | RealSquare | Class | Text | Code | Table => SQUARE_LABELS,
        Circle | Hexagon => ROUND_LABELS,
        Oval => OVAL_LABELS,
        Page => PAGE_LABELS,
        Image => IMAGE_LABELS,
        Parallelogram => PARALLELOGRAM_LABELS,
        Document => DOCUMENT_LABELS,
        Cylinder => CYLINDER_LABELS,
        Queue => QUEUE_LABELS,
        StoredData => STORED_DATA_LABELS,
        Package => PACKAGE_LABELS,
        Step => STEP_LABELS,
        Callout => CALLOUT_LABELS,
        Cloud => CLOUD_LABELS,
        Diamond => DIAMOND_LABELS,
        Person => PERSON_LABELS,
        C4Person => C4_PERSON_LABELS,
    }
}

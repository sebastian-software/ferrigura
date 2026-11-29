// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, d2talalayout/{board_leaf,board_groups}.go.

#[derive(Clone, Copy, Default)]
pub(super) struct Rect {
    pub(super) min_x: i64,
    pub(super) min_y: i64,
    pub(super) max_x: i64,
    pub(super) max_y: i64,
}

impl Rect {
    pub(super) fn of_body([x, y, width, height]: [f64; 4]) -> Self {
        Self::with_size(x as i64, y as i64, width as i64, height as i64)
    }

    pub(super) fn with_size(min_x: i64, min_y: i64, width: i64, height: i64) -> Self {
        Self {
            min_x,
            min_y,
            max_x: min_x + width,
            max_y: min_y + height,
        }
    }

    pub(super) fn union(self, other: Self) -> Self {
        if self.empty() {
            return other;
        }
        if other.empty() {
            return self;
        }
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    pub(super) fn width(self) -> i64 {
        self.max_x - self.min_x
    }
    pub(super) fn height(self) -> i64 {
        self.max_y - self.min_y
    }

    pub(super) fn grow(self, size: i64) -> Self {
        Self {
            min_x: self.min_x - size,
            min_y: self.min_y - size,
            max_x: self.max_x + size,
            max_y: self.max_y + size,
        }
    }

    pub(super) fn empty(self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }

    pub(super) fn inside(self, outer: Self) -> bool {
        self.empty()
            || self.min_x >= outer.min_x
                && self.min_y >= outer.min_y
                && self.max_x <= outer.max_x
                && self.max_y <= outer.max_y
    }

    pub(super) fn translate(self, [x, y]: [i64; 2]) -> Self {
        Self {
            min_x: self.min_x + x,
            min_y: self.min_y + y,
            max_x: self.max_x + x,
            max_y: self.max_y + y,
        }
    }

    pub(super) fn outer([x, y, w, h]: [f64; 4]) -> Self {
        Self {
            min_x: x.floor() as i64,
            min_y: y.floor() as i64,
            max_x: (x + w).ceil() as i64,
            max_y: (y + h).ceil() as i64,
        }
    }

    pub(super) fn body(self) -> [f64; 4] {
        [
            self.min_x as f64,
            self.min_y as f64,
            self.width() as f64,
            self.height() as f64,
        ]
    }

    pub(super) fn overlaps(self, other: Self) -> bool {
        !self.empty()
            && !other.empty()
            && self.min_x < other.max_x
            && other.min_x < self.max_x
            && self.min_y < other.max_y
            && other.min_y < self.max_y
    }
}

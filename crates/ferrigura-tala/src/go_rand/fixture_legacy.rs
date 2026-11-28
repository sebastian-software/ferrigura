// SPDX-License-Identifier: BSD-3-Clause
// Copyright 2009 The Go Authors. All rights reserved.
// Test fixture source ported from Go 1.27.4 math/rand/{rng,rand}.go.

mod cooked;
use cooked::COOKED;

/// The stream from Go's `rand.New(rand.NewSource(seed))` used in oracle fixtures.
pub(crate) struct LegacyRand {
    tap: usize,
    feed: usize,
    state: [u64; COOKED.len()],
}

impl LegacyRand {
    pub(crate) fn new(seed: i64) -> Self {
        const MODULUS: i64 = i32::MAX as i64;
        let mut x = seed.rem_euclid(MODULUS);
        if x == 0 {
            x = 89_482_311;
        }
        let mut advance = || {
            x = (48_271 * x) % MODULUS;
            x as u64
        };
        for _ in 0..20 {
            advance();
        }
        let state = COOKED.map(|cooked| {
            let high = advance();
            let middle = advance();
            let low = advance();
            (high << 40) ^ (middle << 20) ^ low ^ cooked
        });
        Self {
            tap: 0,
            feed: state.len() - 273,
            state,
        }
    }

    fn int63(&mut self) -> u64 {
        self.tap = (self.tap + self.state.len() - 1) % self.state.len();
        self.feed = (self.feed + self.state.len() - 1) % self.state.len();
        let value = self.state[self.feed].wrapping_add(self.state[self.tap]);
        self.state[self.feed] = value;
        value & (i64::MAX as u64)
    }

    pub(crate) fn intn(&mut self, bound: u64) -> u64 {
        assert!((1..=i64::MAX as u64).contains(&bound));
        let (range, shift) = if bound <= i32::MAX as u64 {
            (1_u64 << 31, 32)
        } else {
            (1_u64 << 63, 0)
        };
        if bound.is_power_of_two() {
            return (self.int63() >> shift) & (bound - 1);
        }
        let limit = range - 1 - range % bound;
        loop {
            let value = self.int63() >> shift;
            if value <= limit {
                return value % bound;
            }
        }
    }

    pub(crate) fn float64(&mut self) -> f64 {
        loop {
            let value = self.int63() as f64 / (1_u64 << 63) as f64;
            if value < 1.0 {
                return value;
            }
        }
    }
}

#[test]
fn matches_go_math_rand_stream() {
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut retain = |value: u64| {
        digest = (digest ^ value).wrapping_mul(0x0100_0000_01b3);
    };
    for seed in [-77352, -1, 0, 1, 0x7a1a3, 2_147_483_647] {
        let mut rng = LegacyRand::new(seed);
        for _ in 0..128 {
            for bound in [1, 2, 9, 13, 60, (1 << 30) + 1, 1 << 40, (1 << 59) + 13] {
                retain(rng.intn(bound));
            }
            retain(rng.float64().to_bits());
        }
    }
    assert_eq!(digest, 0xf864_9997_d39f_ed74);
}

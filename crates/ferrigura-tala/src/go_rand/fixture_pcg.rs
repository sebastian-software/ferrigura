// SPDX-License-Identifier: BSD-3-Clause
// Adapted from Go, copyright 2009, 2023 The Go Authors.
// Go math/rand/v2 PCG and IntN on a 64-bit target for the pinned test fixture.
pub(crate) struct GoFixturePcg(u128);

impl GoFixturePcg {
    pub(crate) fn new(high: u64, low: u64) -> Self {
        Self((u128::from(high) << 64) | u128::from(low))
    }

    fn next(&mut self) -> u64 {
        const MULTIPLIER: u128 = (2549297995355413924_u128 << 64) + 4865540595714422341;
        const INCREMENT: u128 = (6364136223846793005_u128 << 64) + 1442695040888963407;
        self.0 = self.0.wrapping_mul(MULTIPLIER).wrapping_add(INCREMENT);
        let low = self.0 as u64;
        let mut high = (self.0 >> 64) as u64;
        high ^= high >> 32;
        high = high.wrapping_mul(0xda942042e4dd58b5);
        high ^= high >> 48;
        high.wrapping_mul(low | 1)
    }

    pub(crate) fn below(&mut self, limit: u64) -> f64 {
        f64::from(u32::try_from(self.intn(usize::try_from(limit).unwrap())).unwrap())
    }

    pub(crate) fn intn(&mut self, limit: usize) -> usize {
        let limit = u64::try_from(limit).unwrap();
        if limit.is_power_of_two() {
            return (self.next() & (limit - 1)) as usize;
        }
        let threshold = limit.wrapping_neg() % limit;
        loop {
            let product = u128::from(self.next()) * u128::from(limit);
            if product as u64 >= threshold {
                return (product >> 64) as usize;
            }
        }
    }
}

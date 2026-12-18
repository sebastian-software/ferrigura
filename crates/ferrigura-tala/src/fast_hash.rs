// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Fast non-cryptographic hasher for internal integer- and tuple-keyed maps and sets.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

const FX_SEED: u64 = 0x517cc1b727220a95;

#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct FastBuildHasher;

pub(crate) struct FastHasher(u64);

pub(crate) type FastHashMap<K, V> = HashMap<K, V, FastBuildHasher>;
pub(crate) type FastHashSet<K> = HashSet<K, FastBuildHasher>;

impl BuildHasher for FastBuildHasher {
    type Hasher = FastHasher;

    #[inline]
    fn build_hasher(&self) -> Self::Hasher {
        FastHasher(0)
    }
}

impl FastHasher {
    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(FX_SEED);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let word = u64::from_ne_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]);
            self.mix(word);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let word = u64::from(u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
            self.mix(word);
            bytes = &bytes[4..];
        }
        if bytes.len() >= 2 {
            let word = u64::from(u16::from_ne_bytes([bytes[0], bytes[1]]));
            self.mix(word);
            bytes = &bytes[2..];
        }
        if let Some(&b) = bytes.first() {
            self.mix(u64::from(b));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.mix(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.mix(i);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.mix(i as u64);
    }

    #[inline]
    fn write_i8(&mut self, i: i8) {
        self.mix(i as u8 as u64);
    }

    #[inline]
    fn write_i16(&mut self, i: i16) {
        self.mix(i as u16 as u64);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.mix(i as u32 as u64);
    }

    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.mix(i as u64);
    }

    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.mix(i as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        // Avalanche high bits down so keys with many trailing zeros (such as integer-valued
        // IEEE-754 `f64` coordinate bits) distribute evenly across low bucket-index bits.
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::hash::BuildHasher;

    use super::FastBuildHasher;

    #[test]
    fn integer_valued_f64_keys_distribute_across_low_bits() {
        let builder = FastBuildHasher;
        let mut low_buckets = HashSet::new();
        for i in 0..4096 {
            let bits = (i as f64).to_bits();
            let h = builder.hash_one(bits);
            low_buckets.insert(h & 0xfff);
        }
        assert!(
            low_buckets.len() > 2000,
            "expected > 2000 distinct 12-bit buckets for 4096 f64 keys, got {}",
            low_buckets.len()
        );
    }
}

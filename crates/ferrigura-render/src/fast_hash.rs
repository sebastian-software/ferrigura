//! Fast deterministic non-cryptographic hasher for internal renderer lookup maps and sets.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

const FX_SEED: u64 = 0x517c_c1b7_2722_0a95;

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
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^ (h >> 33)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(write: impl FnOnce(&mut FastHasher)) -> u64 {
        let mut hasher = FastBuildHasher.build_hasher();
        write(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn a_signed_integer_hashes_as_its_unsigned_bits() {
        assert_eq!(hash(|h| h.write_i8(-1)), hash(|h| h.write_u8(u8::MAX)));
        assert_eq!(hash(|h| h.write_i16(-1)), hash(|h| h.write_u16(u16::MAX)));
        assert_eq!(hash(|h| h.write_i32(-1)), hash(|h| h.write_u32(u32::MAX)));
        assert_eq!(hash(|h| h.write_i64(-1)), hash(|h| h.write_u64(u64::MAX)));
        assert_eq!(
            hash(|h| h.write_isize(-1)),
            hash(|h| h.write_usize(usize::MAX))
        );
    }

    #[test]
    fn bytes_hash_in_words_of_eight_four_two_and_one() {
        let bytes: Vec<u8> = (1..=15).collect();
        let mut seen = FastHashSet::default();
        for length in 0..=bytes.len() {
            assert!(seen.insert(hash(|h| h.write(&bytes[..length]))), "{length}");
        }
        // A tail of fewer than eight bytes is read as one word of its own width.
        assert_eq!(
            hash(|h| h.write(&[1, 0, 0, 0])),
            hash(|h| h.write_u32(u32::from_ne_bytes([1, 0, 0, 0])))
        );
        assert_eq!(hash(|h| h.write(&[7])), hash(|h| h.write_u8(7)));
    }
}

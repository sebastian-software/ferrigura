// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/graph.go.

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct StateHash(u64);

impl StateHash {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    pub(crate) fn header(flags: u8, [cell, turn, non_center_port, crossing]: [f64; 4]) -> Self {
        Self(Self::OFFSET)
            .byte(flags)
            .word(cell.to_bits())
            .word(turn.to_bits())
            .word(non_center_port.to_bits())
            .word(crossing.to_bits())
    }

    pub(crate) fn node(
        self,
        id: i64,
        geometry: Option<[u64; 4]>,
        edges: impl Iterator<Item = i64>,
    ) -> Option<Self> {
        let [x, y, width, height] = geometry?;
        Some(edges.fold(
            self.entity(id).word(x).word(y).word(width).word(height),
            Self::entity,
        ))
    }

    pub(crate) fn finish(self, abductions: impl Iterator<Item = (i64, [Option<i64>; 4])>) -> u64 {
        abductions
            .fold(self, |hash, (edge, ordered_endpoints)| {
                ordered_endpoints
                    .into_iter()
                    .flatten()
                    .fold(hash.entity(edge), Self::entity)
            })
            .0
    }

    fn entity(self, id: i64) -> Self {
        self.word(u64::from_le_bytes(id.to_le_bytes()))
    }

    /// Hashes the eight bytes from the lowest. A zero byte only multiplies, so the zero bytes at
    /// either end, those of a small id or of a whole coordinate, take one multiplication.
    fn word(self, word: u64) -> Self {
        if word <= 0xff {
            return Self((self.0 ^ word).wrapping_mul(Self::PRIME.wrapping_pow(8)));
        }
        if word.trailing_zeros() >= 32 {
            let skipped = Self(self.0.wrapping_mul(Self::PRIME.wrapping_pow(4)));
            return word.to_le_bytes()[4..]
                .iter()
                .copied()
                .fold(skipped, Self::byte);
        }
        word.to_le_bytes().into_iter().fold(self, Self::byte)
    }

    fn byte(self, byte: u8) -> Self {
        Self((self.0 ^ u64::from(byte)).wrapping_mul(Self::PRIME))
    }
}

#[cfg(test)]
mod tests {
    use super::StateHash;

    #[test]
    fn a_word_hashes_as_its_bytes() {
        let coordinates =
            [0.0, -0.0, 1.0, 40.0, -1234.5, 0.1, f64::MAX, f64::NAN].map(f64::to_bits);
        let ids = [1, 0xff, 0x100, 0xffff_ffff, 1 << 32, 1 << 63, u64::MAX];
        for word in coordinates.into_iter().chain(ids) {
            let start = StateHash(StateHash::OFFSET);
            let bytes = word.to_le_bytes().into_iter().fold(start, StateHash::byte);
            assert_eq!(start.word(word).0, bytes.0, "{word:#x}");
        }
    }
}

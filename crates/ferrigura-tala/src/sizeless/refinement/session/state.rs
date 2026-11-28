// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placementcost/graph.go.

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::sizeless::refinement) struct StateHash(u64);

impl StateHash {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    pub(super) fn header(flags: u8, [cell, turn, non_center_port, crossing]: [f64; 4]) -> Self {
        Self(Self::OFFSET)
            .byte(flags)
            .word(cell.to_bits())
            .word(turn.to_bits())
            .word(non_center_port.to_bits())
            .word(crossing.to_bits())
    }

    pub(super) fn node(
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

    pub(super) fn finish(self, abductions: impl Iterator<Item = (i64, [Option<i64>; 4])>) -> u64 {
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

    fn word(self, word: u64) -> Self {
        word.to_le_bytes().into_iter().fold(self, Self::byte)
    }

    fn byte(self, byte: u8) -> Self {
        Self((self.0 ^ u64::from(byte)).wrapping_mul(Self::PRIME))
    }
}

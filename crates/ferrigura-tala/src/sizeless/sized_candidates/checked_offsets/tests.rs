// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/placement/optimizer_unoccupied_test.go.

use super::*;
use crate::go_rand::fixture_legacy::LegacyRand;

#[test]
fn checked_offsets_match_go_map_operations_and_rollback() {
    let mut random = LegacyRand::new(3);
    let values = [0.0, -0.0, 1.0, -1.0, 2.5, f64::NAN, 1.0e9, -7.0];
    let pick = |random: &mut LegacyRand| {
        values[usize::try_from(random.intn(values.len() as u64)).unwrap()]
    };
    let draw = |random: &mut LegacyRand| f64::from(u32::try_from(random.intn(40)).unwrap());
    let mut set = CheckedOffsets::default();
    let mut reference: Vec<Point> = Vec::new();
    let mut rollbacks = 0;
    for _ in 0..20_000 {
        let key = Point {
            x: pick(&mut random) + draw(&mut random),
            y: pick(&mut random) - draw(&mut random),
        };
        let found = reference
            .iter()
            .any(|item| item.x == key.x && item.y == key.y);
        assert_eq!(set.contains(key), found);
        assert_eq!(set.register(key).unwrap(), !found);
        if !found {
            reference.push(key);
        }
        assert_eq!(set.keys.len(), reference.len());
        if random.intn(500) == 0 {
            let mark =
                usize::try_from(random.intn(u64::try_from(set.keys.len() + 1).unwrap())).unwrap();
            set.truncate(mark);
            reference.truncate(mark);
            assert_eq!(set.keys.len(), reference.len());
            rollbacks += 1;
        }
    }
    assert!(rollbacks > 0);
    set.clear();
    assert!(set.keys.is_empty());
    assert!(set.slots.iter().all(|&slot| slot == 0));
}

// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/routing/route_stage_guard.go.

use super::SourceRouteGuard;
use crate::Error;

pub(super) fn stable_sort<T: Copy>(
    values: &mut [T],
    mut less: impl FnMut(T, T) -> bool,
    work: &mut SourceRouteGuard<'_>,
) -> Result<(), Error> {
    let length = values.len();
    if length < 2 {
        return work.step();
    }
    let mut scratch = values.to_vec();
    let mut width = 1;
    while width < length {
        for start in (0..length).step_by(2 * width) {
            let middle = (start + width).min(length);
            let end = (start + 2 * width).min(length);
            let mut left = start;
            let mut right = middle;
            for output in &mut scratch[start..end] {
                work.step()?;
                if left == middle || right < end && less(values[right], values[left]) {
                    *output = values[right];
                    right += 1;
                } else {
                    *output = values[left];
                    left += 1;
                }
            }
        }
        work.add(length as u64)?;
        values.copy_from_slice(&scratch);
        if width > length / 2 {
            break;
        }
        width *= 2;
    }
    Ok(())
}

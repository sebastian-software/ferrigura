// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/labeling/guard.go.

/// Stably sorts stage-owned scratch while checking each merge operation.
pub(crate) fn sort_checked<T: Copy, E>(
    items: &mut Vec<T>,
    less: impl Fn(T, T) -> bool,
    mut step: impl FnMut() -> Result<(), E>,
) -> Result<(), E> {
    if items.len() < 2 {
        return Ok(());
    }
    let mut buffer = vec![items[0]; items.len()];
    let mut width = 1;
    while width < items.len() {
        for start in (0..items.len()).step_by(width * 2) {
            let middle = (start + width).min(items.len());
            let end = (start + 2 * width).min(items.len());
            let mut left = start;
            let mut right = middle;
            for slot in &mut buffer[start..end] {
                step()?;
                if right == end || left < middle && !less(items[right], items[left]) {
                    *slot = items[left];
                    left += 1;
                } else {
                    *slot = items[right];
                    right += 1;
                }
            }
        }
        std::mem::swap(items, &mut buffer);
        width *= 2;
    }
    Ok(())
}

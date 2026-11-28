// SPDX-License-Identifier: BSD-3-Clause
// Copyright 2022 The Go Authors. All rights reserved.
// Adapted from Go 1.27.4 src/sort/{sort,zsortfunc}.go. See LICENSE-GO.

// The ordinary adapter admits up to 32 routes. The Go sorter uses only the
// median-of-three pivot and never shifts a partially ordered range at this
// size. The exact permutation of equal coordinates is observable because the
// duplicate-route stage compares the source and target lists by identity.
pub(super) fn sort(entries: &mut [usize], less: impl Fn(usize, usize) -> bool) {
    debug_assert!(entries.len() <= crate::MAX_EDGES && entries.len() < 50);
    let end = entries.len();
    let limit = usize::BITS - end.leading_zeros();
    pdqsort(entries, 0, end, limit, &less);
}

fn pdqsort(
    entries: &mut [usize],
    mut start: usize,
    mut end: usize,
    mut limit: u32,
    less: &impl Fn(usize, usize) -> bool,
) {
    let mut balanced = true;
    let mut partitioned = true;
    loop {
        let length = end - start;
        if length <= 12 {
            for index in start + 1..end {
                let mut at = index;
                while at > start && less(entries[at], entries[at - 1]) {
                    entries.swap(at, at - 1);
                    at -= 1;
                }
            }
            return;
        }
        if limit == 0 {
            heapsort(&mut entries[start..end], less);
            return;
        }
        if !balanced {
            scatter(&mut entries[start..end]);
            limit -= 1;
        }
        let [a, b, c] = [1, 2, 3].map(|quartile| start + quartile * (length / 4));
        let mut swaps = 0;
        let mut pair = |a, b| {
            if less(entries[b], entries[a]) {
                swaps += 1;
                (b, a)
            } else {
                (a, b)
            }
        };
        let (a, b) = pair(a, b);
        let (b, _) = pair(b, c);
        let (_, pivot) = pair(a, b);
        if balanced
            && partitioned
            && swaps == 0
            && entries[start..end]
                .windows(2)
                .all(|pair| !less(pair[1], pair[0]))
        {
            return;
        }
        if start > 0 && !less(entries[start - 1], entries[pivot]) {
            start = partition_equal(entries, start, end, pivot, less);
            continue;
        }
        let (mid, untouched) = partition(entries, start, end, pivot, less);
        partitioned = untouched;
        let left = mid - start;
        let right = end - mid;
        if left < right {
            balanced = left >= length / 8;
            pdqsort(entries, start, mid, limit, less);
            start = mid + 1;
        } else {
            balanced = right >= length / 8;
            pdqsort(entries, mid + 1, end, limit, less);
            end = mid;
        }
    }
}

fn partition(
    entries: &mut [usize],
    start: usize,
    end: usize,
    pivot: usize,
    less: &impl Fn(usize, usize) -> bool,
) -> (usize, bool) {
    entries.swap(start, pivot);
    let mut left = start + 1;
    let mut right = end - 1;
    let mut untouched = true;
    loop {
        while left <= right && less(entries[left], entries[start]) {
            left += 1;
        }
        while left <= right && !less(entries[right], entries[start]) {
            right -= 1;
        }
        if left > right {
            break;
        }
        entries.swap(left, right);
        untouched = false;
        left += 1;
        right -= 1;
    }
    entries.swap(right, start);
    (right, untouched)
}

fn partition_equal(
    entries: &mut [usize],
    start: usize,
    end: usize,
    pivot: usize,
    less: &impl Fn(usize, usize) -> bool,
) -> usize {
    entries.swap(start, pivot);
    let mut left = start + 1;
    let mut right = end - 1;
    loop {
        while left <= right && !less(entries[start], entries[left]) {
            left += 1;
        }
        while left <= right && less(entries[start], entries[right]) {
            right -= 1;
        }
        if left > right {
            return left;
        }
        entries.swap(left, right);
        left += 1;
        right -= 1;
    }
}

fn scatter(entries: &mut [usize]) {
    let len = entries.len();
    let mut random = len as u64;
    let mask = (1 << (usize::BITS - len.leading_zeros())) - 1;
    let center = (len / 4) * 2;
    for index in center - 1..=center + 1 {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let other = (random & mask as u64) as usize;
        entries.swap(index, if other >= len { other - len } else { other });
    }
}

fn heapsort(entries: &mut [usize], less: &impl Fn(usize, usize) -> bool) {
    fn sift_down(entries: &mut [usize], mut root: usize, less: &impl Fn(usize, usize) -> bool) {
        while let Some(&left) = entries.get(root * 2 + 1) {
            let mut child = root * 2 + 1;
            if entries
                .get(child + 1)
                .is_some_and(|&right| less(left, right))
            {
                child += 1;
            }
            if !less(entries[root], entries[child]) {
                return;
            }
            entries.swap(root, child);
            root = child;
        }
    }
    for root in (0..=(entries.len() - 1) / 2).rev() {
        sift_down(entries, root, less);
    }
    for last in (0..entries.len()).rev() {
        entries.swap(0, last);
        sift_down(&mut entries[..last], 0, less);
    }
}

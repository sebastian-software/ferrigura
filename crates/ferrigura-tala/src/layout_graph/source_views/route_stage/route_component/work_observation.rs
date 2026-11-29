// SPDX-License-Identifier: MPL-2.0

use std::cell::RefCell;

thread_local! {
    static SAMPLES: RefCell<Option<Vec<u64>>> = const { RefCell::new(None) };
}

pub(crate) fn observe_search_work<T>(route: impl FnOnce() -> T) -> (T, Vec<u64>) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            SAMPLES.with(|samples| samples.borrow_mut().take());
        }
    }

    SAMPLES.with(|samples| assert!(samples.borrow_mut().replace(Vec::new()).is_none()));
    let _reset = Reset;
    let result = route();
    let used = SAMPLES.with(|samples| samples.borrow_mut().take().unwrap());
    (result, used)
}

pub(super) fn record(used: u64) {
    SAMPLES.with(|samples| {
        if let Some(samples) = &mut *samples.borrow_mut() {
            samples.push(used);
        }
    });
}

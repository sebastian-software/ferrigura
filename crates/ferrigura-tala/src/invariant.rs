// SPDX-License-Identifier: MPL-2.0
// Source: D2 b463ea5, internal/invariant/errors.go.

use std::borrow::Cow;
use std::fmt;

#[derive(Debug)]
pub(crate) struct Violation {
    reason: Cow<'static, str>,
}

impl Violation {
    pub(crate) fn new(reason: impl Into<Cow<'static, str>>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    pub(crate) fn formatted(reason: fmt::Arguments<'_>) -> Self {
        let reason = reason
            .as_str()
            .map_or_else(|| Cow::Owned(reason.to_string()), Cow::Borrowed);
        Self::new(reason)
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "layout invariant violated: {}", self.reason)
    }
}

impl std::error::Error for Violation {}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, error: Violation, expected: &str) {
        let classified: &dyn std::error::Error = &error;
        assert!(classified.is::<Violation>());
        assert_eq!(classified.to_string(), expected);
        println!("FERRIGURA_INVARIANT {name} {classified}");
    }

    #[test]
    fn source_invariant_retains_the_supplied_reason_and_class() {
        check(
            "new",
            Violation::new("broken ownership"),
            "layout invariant violated: broken ownership",
        );
    }

    #[test]
    fn source_invariant_retains_the_formatted_reason_and_class() {
        let node = std::hint::black_box(42);
        check(
            "formatted",
            Violation::formatted(format_args!("node {node} has no owner")),
            "layout invariant violated: node 42 has no owner",
        );
    }
}

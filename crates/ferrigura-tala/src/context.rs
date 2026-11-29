// SPDX-License-Identifier: MPL-2.0

use std::fmt;

/// Cancellation can be signalled directly or exposed only by an error poll.
#[derive(Clone, Copy)]
pub enum Cancellation<'a> {
    None,
    Signal(&'a dyn Fn() -> Option<CancelReason>),
    Poll(&'a dyn Fn() -> Option<CancelReason>),
}

impl Cancellation<'_> {
    pub(crate) fn reason(self) -> Option<CancelReason> {
        match self {
            Self::None => None,
            Self::Signal(error) | Self::Poll(error) => error(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancelReason {
    Cancelled,
    DeadlineExceeded,
}

impl fmt::Display for CancelReason {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Cancelled => "context canceled",
            Self::DeadlineExceeded => "context deadline exceeded",
        })
    }
}

/// The failure returned by an operation that only observes its context.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Cancelled {
    pub(crate) location: &'static str,
    pub(crate) reason: CancelReason,
}

impl fmt::Display for Cancelled {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}: {}", self.location, self.reason)
    }
}

impl std::error::Error for Cancelled {}

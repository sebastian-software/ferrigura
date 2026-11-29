// SPDX-License-Identifier: MIT

//! Source-level ownership checks for the native TALA port.

mod aliases;
mod resolution;
mod sources;

pub use aliases::{AliasViolation, AliasViolationKind, Owner, aliases};
pub use resolution::{Definition, ModulePath, Resolver, SymbolKind};
pub use sources::{Build, Sources};

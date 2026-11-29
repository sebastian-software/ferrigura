// SPDX-License-Identifier: MIT

//! Source-level ownership checks for the native TALA port.

mod aliases;
mod dependencies;
mod resolution;
mod sources;
mod tala;

pub use aliases::{AliasViolation, AliasViolationKind, Owner, aliases};
pub use dependencies::{DependencyViolation, tala_dependencies};
pub use resolution::{Definition, ModulePath, Resolver, SymbolKind};
pub use sources::{Build, Sources};
pub use tala::{
    AliasReport, Package, UnclassifiedModules, tala_aliases, tala_package, tala_symbol_package,
};

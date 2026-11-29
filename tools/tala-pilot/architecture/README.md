# TALA ownership checks

Run the resolver and alias policy tests with stable Rust.

```sh
cargo test --locked --manifest-path tools/tala-pilot/architecture/Cargo.toml
```

The tool loads the active Rust module tree from `lib.rs`. A caller can supply
each target's `rustc --print cfg` output and enabled Cargo features. The
resolver follows named and glob imports through nested modules and reexports,
preserves Rust visibility and type/value namespaces, and returns the module
where each symbol is declared. Its alias check accepts a module ownership map
and reports transparent aliases, static forwarders, outward reexports and
foreign globs. Named imports, nominal types, function wrappers and constants
are permitted by the Go policy.

The tests cover the four original Go examples and Rust-specific cases. They
also parse both macOS target profiles of the real Ferrigura TALA module tree
and check that routing and GraphJSON resolve graph-owned types at their
declarations.

The resolver inspects source declarations. Rustc still checks type errors,
trait dispatch and macro expansion. Associated paths report the nominal
type or trait owner, and enum variants report their own value binding. A
complete production ownership map and dependency check are still required
before updating the upstream test ledger.

// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;
use std::path::PathBuf;

use syn::spanned::Spanned;
use syn::visit::{self, Visit};

use crate::resolution::Import;
use crate::{Definition, ModulePath, Package, Resolver, SymbolKind, UnclassifiedModules};
use crate::{tala_package, tala_symbol_package};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DependencyViolation {
    pub file: PathBuf,
    pub line: usize,
    pub scope: ModulePath,
    pub target: Definition,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Target {
    Package(Package),
    Sort,
    TypedPool,
    Language,
    RendererProjection,
    HostModel,
    External,
}

const ALGORITHMS: [Package; 10] = [
    Package::Grouping,
    Package::Proximity,
    Package::Trees,
    Package::Hierarchy,
    Package::Packing,
    Package::Placement,
    Package::Labeling,
    Package::Loops,
    Package::Routing,
    Package::Quality,
];

fn target_owner(definition: &Definition) -> Target {
    if definition.kind == SymbolKind::External {
        return match definition.module.segments()[0].as_str() {
            "std" | "core" | "alloc" => Target::Language,
            "d2target" => Target::RendererProjection,
            "d2graph" | "d2fonts" | "ferrigura_model" | "ferrigura_render" | "ferrigura_syntax"
            | "ferrigura_text" => Target::HostModel,
            _ => Target::External,
        };
    }
    match definition.module.segments() {
        [sort, ..] if sort == "go_sort" => Target::Sort,
        // The hasher only backs the Rust maps that stand in for Go's built-in
        // map type, so it counts as part of the language.
        [hash, ..] if hash == "fast_hash" => Target::Language,
        [graph, scratch, ..] if graph == "layout_graph" && scratch == "scratch" => {
            Target::TypedPool
        }
        [] if matches!(
            definition.name.split("::").next().unwrap_or_default(),
            "Point" | "NodeGeometry" | "Error"
        ) =>
        {
            Target::Package(Package::Geometry)
        }
        _ => Target::Package(tala_symbol_package(definition).expect("checked TALA package")),
    }
}

fn forbidden(from: Package, target: Target) -> bool {
    use Package::*;
    use Target::Package as Own;
    if from == Adapter || target == Own(from) {
        return false;
    }
    if matches!(target, Target::HostModel | Target::RendererProjection) {
        return from != LabelGeom || target != Target::RendererProjection;
    }
    if target == Own(PlacementCost) {
        return from != Placement;
    }
    if from == Context {
        // Equivalent of Go's standard context package. This Rust leaf has
        // no dependency on graph operators or work budgets.
        return target != Target::Language;
    }
    if from == PlacementCost {
        return !matches!(
            target,
            Target::Language
                | Target::Sort
                | Target::TypedPool
                | Own(Context | LayoutGraph | Geometry | Invariant)
        );
    }
    if matches!(from, NodeShape | LabelGeom) {
        // Both are leaves in the pinned package policy. Geometry is the
        // Rust port's lower geo/label/shape library, not mutable TALA state.
        return !matches!(target, Own(Geometry) | Target::Language | Target::External);
    }
    let Own(to) = target else {
        return false;
    };
    match from {
        LayoutGraph => {
            matches!(to, Engine | GraphBounds | GraphJson | LayoutTxn) || ALGORITHMS.contains(&to)
        }
        GraphBounds => matches!(to, Engine | GraphJson) || ALGORITHMS.contains(&to),
        GraphJson => matches!(to, Engine | GraphBounds) || ALGORITHMS.contains(&to),
        Engine => to == GraphJson,
        algorithm if ALGORITHMS.contains(&algorithm) => {
            if matches!(to, Engine | GraphJson) {
                return true;
            }
            ALGORITHMS.contains(&to)
                && !match algorithm {
                    Placement => matches!(
                        to,
                        Grouping | Labeling | Loops | Packing | Proximity | Trees
                    ),
                    Routing => matches!(to, Hierarchy | Labeling | Loops | Quality),
                    Quality => to == Labeling,
                    _ => false,
                }
        }
        _ => false,
    }
}

struct Dependencies<'a, 'source> {
    resolver: &'a Resolver<'source>,
    scope: &'a ModulePath,
    file: &'a PathBuf,
    package: Package,
    violations: &'a mut BTreeSet<DependencyViolation>,
}

impl Dependencies<'_, '_> {
    fn report(&mut self, line: usize, target: Definition) {
        if forbidden(self.package, target_owner(&target)) {
            self.violations.insert(DependencyViolation {
                file: self.file.to_owned(),
                line,
                scope: self.scope.to_owned(),
                target,
            });
        }
    }

    fn import(&mut self, import: &Import) {
        let origins = self.resolver.resolve_path(self.scope, &import.path);
        if origins.is_empty() {
            self.external(import.line, &import.path.segments);
        } else {
            for target in origins {
                self.report(import.line, target);
            }
        }
    }

    fn external(&mut self, line: usize, segments: &[String]) {
        let Some((first, tail)) = segments.split_first() else {
            return;
        };
        if matches!(
            first.as_str(),
            "d2target"
                | "d2graph"
                | "d2fonts"
                | "ferrigura_model"
                | "ferrigura_render"
                | "ferrigura_syntax"
                | "ferrigura_text"
                | "serde"
                | "serde_json"
                | "ryu_js"
        ) {
            self.report(
                line,
                Definition {
                    module: ModulePath::root().child(first),
                    name: tail.join("::"),
                    kind: SymbolKind::External,
                },
            );
        }
    }
}

impl<'ast> Visit<'ast> for Dependencies<'_, '_> {
    fn visit_item_mod(&mut self, _: &'ast syn::ItemMod) {
        // Inline modules were loaded by Sources as independent scopes.
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        for import in Import::of(item, self.scope) {
            self.import(&import);
        }
    }

    fn visit_visibility(&mut self, _: &'ast syn::Visibility) {
        // Restricted visibility names an ancestor allowed to see an item.
        // It does not import or reference that owner's APIs.
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        if path.segments.len() > 1 {
            let line = path.span().start().line;
            let origins = self.resolver.resolve(self.scope, path);
            if origins.is_empty() {
                let path = crate::resolution::Path::from_syn(path);
                self.external(line, &path.segments);
            } else {
                for target in origins {
                    self.report(line, target);
                }
            }
        }
        visit::visit_path(self, path);
    }
}

/// Checks the explicit package dependencies of each enabled native source
/// module. Proof code is included, so callers can review its actual scope.
pub fn tala_dependencies(
    resolver: &Resolver<'_>,
) -> Result<Vec<DependencyViolation>, UnclassifiedModules> {
    let missing: Vec<_> = resolver
        .modules()
        .filter(|module| tala_package(module).is_none())
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(UnclassifiedModules(missing));
    }

    let mut violations = BTreeSet::new();
    for (scope, module) in &resolver.sources.modules {
        let mut visitor = Dependencies {
            resolver,
            scope,
            file: &module.file,
            package: tala_package(scope).expect("checked TALA package"),
            violations: &mut violations,
        };
        for item in &module.items {
            visitor.visit_item(item);
        }
    }
    Ok(violations.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use crate::{Build, Sources};

    use super::*;

    #[test]
    fn package_dependencies_follow_the_pinned_sibling_and_leaf_rules() {
        for from in ALGORITHMS {
            for to in ALGORITHMS {
                let permitted = from == to
                    || matches!(
                        (from, to),
                        (
                            Package::Placement,
                            Package::Grouping
                                | Package::Labeling
                                | Package::Loops
                                | Package::Packing
                                | Package::Proximity
                                | Package::Trees
                        ) | (
                            Package::Routing,
                            Package::Hierarchy
                                | Package::Labeling
                                | Package::Loops
                                | Package::Quality
                        ) | (Package::Quality, Package::Labeling)
                    );
                assert_eq!(
                    forbidden(from, Target::Package(to)),
                    !permitted,
                    "{from:?} -> {to:?}"
                );
            }
        }
        for leaf in [
            Package::NodeShape,
            Package::LabelGeom,
            Package::PlacementCost,
        ] {
            assert!(forbidden(leaf, Target::Package(Package::Routing)));
            assert!(!forbidden(leaf, Target::Package(Package::Geometry)));
            assert!(forbidden(leaf, Target::HostModel));
        }
        assert!(!forbidden(Package::LabelGeom, Target::RendererProjection));
        assert!(forbidden(Package::Routing, Target::RendererProjection));
        assert!(forbidden(
            Package::LayoutGraph,
            Target::Package(Package::LayoutTxn)
        ));
        assert!(forbidden(
            Package::Engine,
            Target::Package(Package::GraphJson)
        ));
        assert!(forbidden(
            Package::Quality,
            Target::Package(Package::PlacementCost)
        ));
        assert!(forbidden(Package::PlacementCost, Target::External));
        assert!(!forbidden(Package::PlacementCost, Target::Language));
        assert!(!forbidden(Package::PlacementCost, Target::Sort));
        assert!(!forbidden(Package::PlacementCost, Target::TypedPool));
        assert!(!forbidden(
            Package::PlacementCost,
            Target::Package(Package::Context)
        ));
        assert!(forbidden(
            Package::PlacementCost,
            Target::Package(Package::Utility)
        ));
        assert!(forbidden(
            Package::Context,
            Target::Package(Package::Utility)
        ));
        assert!(forbidden(
            Package::Context,
            Target::Package(Package::LayoutGraph)
        ));
        assert!(!forbidden(Package::Context, Target::Language));
    }

    #[test]
    fn dependency_check_follows_import_aliases_blocks_and_qualified_paths() {
        let source = Sources::parse(
            r#"
            pub mod source_engine { pub fn run() {} }
            pub mod geometry { pub struct Leaf; }
            pub mod route_output { pub use crate::source_engine as disguised; }
            pub mod labeling {
                use crate::{geometry::Leaf, route_output::disguised as proxy};
                fn misplaced() {
                    use crate::source_engine::run as run_engine;
                    run_engine();
                    proxy::run();
                }
                fn qualified() { crate::source_engine::run(); }
                fn host(_: ferrigura_model::Graph) {}
                #[cfg(test)]
                fn omitted() { crate::source_engine::run(); }
            }
        "#,
            &Build::default(),
        )
        .unwrap();
        let findings = tala_dependencies(&Resolver::new(&source)).unwrap();
        assert_eq!(findings.len(), 5, "{findings:#?}");
        assert!(
            findings
                .iter()
                .all(|hit| hit.scope.segments() == ["labeling"])
        );
        assert!(
            findings
                .iter()
                .any(|hit| hit.target.module.segments() == ["ferrigura_model"])
        );
        assert!(!findings.iter().any(|hit| hit.target.name == "Leaf"));
    }

    #[test]
    fn restricted_visibility_does_not_reference_its_ancestor_api() {
        let source = Sources::parse(
            r#"
            mod sizeless {
                fn place() {}
                mod sized_cost {
                    mod table_columns {
                        pub(in crate::sizeless) struct Column;
                        pub(in crate::sizeless) fn measure(_: Column) {
                            crate::sizeless::place();
                        }
                    }
                }
            }
            "#,
            &Build::default(),
        )
        .unwrap();

        let findings = tala_dependencies(&Resolver::new(&source)).unwrap();
        assert_eq!(findings.len(), 1, "{findings:#?}");
        assert_eq!(findings[0].target.name, "place");
    }

    #[test]
    fn native_engine_has_no_link_dependency_on_the_host_model() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let output = Command::new(env!("CARGO"))
            .current_dir(root)
            .args([
                "tree",
                "--locked",
                "--offline",
                "-p",
                "ferrigura-tala",
                "-e",
                "normal",
                "--depth",
                "1",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ])
            .output()
            .unwrap();
        let tree = std::str::from_utf8(&output.stdout).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        for name in tree
            .lines()
            .skip(1)
            .filter_map(|line| line.split_whitespace().next())
        {
            assert!(
                !matches!(
                    name,
                    "ferrigura-model"
                        | "ferrigura-render"
                        | "ferrigura-syntax"
                        | "ferrigura-text"
                        | "d2graph"
                        | "d2fonts"
                        | "d2target"
                ),
                "{tree}"
            );
        }
    }
}

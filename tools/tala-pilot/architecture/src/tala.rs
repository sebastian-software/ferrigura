// SPDX-License-Identifier: MIT

use std::error::Error;
use std::fmt;

use crate::aliases::aliases_using;
use crate::{AliasViolation, Definition, ModulePath, Owner, Resolver};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Package {
    LayoutGraph,
    LayoutTxn,
    Grouping,
    Proximity,
    Trees,
    Hierarchy,
    Packing,
    Placement,
    Labeling,
    LabelGeom,
    Loops,
    Routing,
    Quality,
    PlacementCost,
    Context,
    GraphBounds,
    GraphJson,
    NodeShape,
    Engine,
    Adapter,
    Geometry,
    Invariant,
    Utility,
}

impl Package {
    fn alias_owner(self) -> Owner<'static> {
        use Package::*;
        match self {
            LayoutGraph => Owner::Graph,
            Grouping => Owner::Algorithm("grouping"),
            Proximity => Owner::Algorithm("proximity"),
            Trees => Owner::Algorithm("trees"),
            Hierarchy => Owner::Algorithm("hierarchy"),
            Packing => Owner::Algorithm("packing"),
            Placement => Owner::Algorithm("placement"),
            Labeling => Owner::Algorithm("labeling"),
            Loops => Owner::Algorithm("loops"),
            Routing => Owner::Algorithm("routing"),
            Quality => Owner::Algorithm("quality"),
            _ => Owner::Other,
        }
    }
}

/// The pinned source's logical packages. Extension impls on the graph live
/// beside arena data in Rust. Their algorithms retain their own package role.
pub fn tala_package(module: &ModulePath) -> Option<Package> {
    use Package::*;
    let segments: Vec<_> = module.segments().iter().map(String::as_str).collect();
    match segments.as_slice() {
        [] => Some(Adapter),
        ["balance" | "simplify", ..] => Some(Routing),
        ["routing", ..] => Some(Loops),
        ["node_shape", ..] => Some(NodeShape),
        ["label_geometry", "route", ..] => Some(LabelGeom),
        ["geometry" | "label_geometry", ..] => Some(Geometry),
        ["ovg_seed", ..] => Some(Routing),
        ["labeling", ..] => Some(Labeling),
        ["quality", ..] => Some(Quality),
        ["initialize" | "stress_initialize" | "normalize", ..] => Some(Placement),
        ["placement" | "sizeless", "sized_cost", ..] => Some(PlacementCost),
        [
            "placement",
            "repack" | "routed_container" | "routed_inventory",
            ..,
        ] => Some(Packing),
        ["placement" | "sizeless", ..] => Some(Placement),
        ["source_engine"] => Some(Engine),
        [
            "source_engine",
            "child_order"
            | "container_direct"
            | "container_padding"
            | "placement_controller"
            | "placement_hierarchy"
            | "placement_scope"
            | "placement_validation"
            | "prescale"
            | "swap",
            ..,
        ] => Some(Placement),
        // Prepare and projection are engine-side adapters to existing records.
        [
            "source_engine",
            "authored_edges" | "authored_objects" | "compact_hierarchy" | "compound_selection"
            | "handoffs" | "loop_clearance" | "ordinary_seed" | "placement_axes" | "projection"
            | "step_grouping" | "tree_captions",
            ..,
        ] => Some(Adapter),
        [
            "source_engine",
            "compound_candidate"
            | "first_routing_proof"
            | "pipeline"
            | "pipeline_graph_proof"
            | "preprocess"
            | "route_reset"
            | "startup_proof",
            ..,
        ] => Some(Engine),
        [
            "compound" | "flat" | "placement_axes" | "positioned_routes" | "route_output"
            | "seed_selection",
            ..,
        ] => Some(Adapter),
        ["context", ..] => Some(Context),
        ["placement_cost", ..] => Some(PlacementCost),
        ["graph_bounds", ..] => Some(GraphBounds),
        ["invariant", ..] => Some(Invariant),
        // Runtime support with no pinned Go counterpart: a hasher for internal
        // maps and the thread pool that evaluates seeds in parallel.
        ["fast_hash" | "go_rand" | "go_sort" | "limits" | "worker_pool", ..] => Some(Utility),
        ["layout_graph", "scratch", ..] => Some(Utility),
        ["layout_graph"] => Some(LayoutGraph),
        ["layout_graph", "source_views"] => Some(LayoutGraph),
        ["layout_graph", "source_views", branch, ..] => source_view_package(branch),
        [
            "layout_graph",
            "ancestry" | "arrangement" | "bounds" | "body_movement" | "edge_appearance"
            | "placement_frames" | "projected_geometry" | "reachability" | "scope_order"
            | "sequence_geometry" | "step_paint",
            ..,
        ] => Some(LayoutGraph),
        ["layout_graph", "geometry", ..] => Some(Geometry),
        [
            "layout_graph",
            "source_clusters" | "source_sequences" | "cluster_workspace" | "leaf_clusters",
            ..,
        ] => Some(Grouping),
        [
            "layout_graph",
            "hierarchy_preprocess" | "source_hierarchy",
            ..,
        ] => Some(Hierarchy),
        [
            "layout_graph",
            "ordinary_trees" | "source_trees" | "tree_preprocess",
            ..,
        ] => Some(Trees),
        [
            "layout_graph",
            "compound_placement" | "ordinary_placement" | "prescale" | "route_jitter",
            ..,
        ] => Some(Placement),
        ["layout_graph", "route_port", ..] => Some(Routing),
        ["layout_graph", "scoring_hash", ..] => Some(PlacementCost),
        ["layout_graph", "topology" | "pilot", ..] => Some(Adapter),
        _ => None,
    }
}

fn source_view_package(branch: &str) -> Option<Package> {
    use Package::*;
    match branch {
        "abduction"
        | "ancestry"
        | "clone"
        | "container_padding"
        | "cost_cache"
        | "decorations"
        | "distance_islands"
        | "edge_routes"
        | "edge_snapshot"
        | "frame_fit"
        | "label_geometry"
        | "nested_geometry"
        | "node_motion"
        | "overlap"
        | "placement_nears"
        | "positioned_preflight"
        | "preflight"
        | "reachability"
        | "record_metadata"
        | "scope_order"
        | "split"
        | "table_ports"
        | "topology_slice" => Some(LayoutGraph),
        "align"
        | "balance_symmetry"
        | "cluster_optimization"
        | "compaction"
        | "dejitter"
        | "equidistance"
        | "gap_normalization"
        | "optimizer_geometry"
        | "optimizer_image"
        | "optimizer_snapshot"
        | "sized_optimizer"
        | "sizeless_optimizer"
        | "swap_nodes"
        | "transpose" => Some(Placement),
        "cluster_discovery" | "cluster_formation" | "cluster_lifecycle" | "join_islands" => {
            Some(Grouping)
        }
        "common_uncles" | "herds" | "hubs" | "nears" => Some(Proximity),
        "combine" | "packing" => Some(Packing),
        "label_placement" => Some(Labeling),
        "route_stage" => Some(Routing),
        "inspection" => Some(Quality),
        "scoring" => Some(PlacementCost),
        "graph_json" => Some(GraphJson),
        "shape_fit" => Some(Geometry),
        "snapshot" => Some(LayoutGraph),
        "branch_slots" | "centered_branches" | "completed_result" | "root_polish"
        | "step_adapter" | "tree_caption_tile" | "proof_exports" => Some(Adapter),
        "compound_routes" | "engine_graph_assertions" => Some(Engine),
        "coordinate_stages" => Some(Placement),
        _ => None,
    }
}

/// Canonical records in source files that also implement a different package.
pub fn tala_symbol_package(symbol: &Definition) -> Option<Package> {
    let module = symbol.module.segments();
    let name = symbol.name.as_str();
    let graph_owned = (module == ["layout_graph", "source_views", "herds"]
        && matches!(name, "HerdId" | "HerdOrientation" | "HerdAssignment"))
        || (module == ["layout_graph", "geometry"] && name == "LoopExtents");
    if graph_owned {
        return Some(Package::LayoutGraph);
    }
    tala_package(&symbol.module)
}

#[derive(Debug)]
pub struct UnclassifiedModules(pub Vec<ModulePath>);

impl fmt::Display for UnclassifiedModules {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "TALA modules missing logical ownership: ")?;
        for (index, path) in self.0.iter().enumerate() {
            if index > 0 {
                write!(out, ", ")?;
            }
            write!(out, "{}", path.segments().join("::"))?;
        }
        Ok(())
    }
}

impl Error for UnclassifiedModules {}

/// The compiled proof bridge remains identifiable even though its snapshots
/// are not part of ordinary production layout.
#[derive(Debug, Default)]
pub struct AliasReport {
    pub production: Vec<AliasViolation>,
    pub proof: Vec<AliasViolation>,
}

pub fn tala_aliases(resolver: &Resolver<'_>) -> Result<AliasReport, UnclassifiedModules> {
    let missing: Vec<_> = resolver
        .modules()
        .filter(|module| tala_package(module).is_none())
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(UnclassifiedModules(missing));
    }

    let (proof, production) = aliases_using(
        resolver,
        |module| {
            tala_package(module)
                .expect("checked module catalog")
                .alias_owner()
        },
        |symbol| {
            tala_symbol_package(symbol)
                .expect("checked symbol module")
                .alias_owner()
        },
    )
    .into_iter()
    .partition(|violation| {
        violation
            .scope
            .segments()
            .iter()
            .any(|name| name == "proof" || name == "probe" || name.ends_with("_proof"))
    });

    Ok(AliasReport { production, proof })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use syn::parse_quote;

    use crate::{AliasViolationKind, Build, Sources};

    use super::*;

    #[test]
    fn algorithm_packages_do_not_alias_ownership_apis() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/ferrigura-tala/src/lib.rs");
        for target in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
            let cfg = Command::new(rustc)
                .args(["--print", "cfg", "--target", target])
                .output()
                .unwrap();
            assert!(
                cfg.status.success(),
                "{target}: {}",
                String::from_utf8_lossy(&cfg.stderr)
            );
            let cfg = std::str::from_utf8(&cfg.stdout).unwrap();
            let production = Sources::read(&root, &Build::from_rustc_cfg(cfg).unwrap()).unwrap();
            let names = ["layout_graph", "source_views", "route_stage"];
            let runtime_name = [names[0], names[1], names[2], "graph"];
            let proof_name = [names[0], names[1], names[2], "proof"];
            assert!(
                production
                    .modules
                    .contains_key(&ModulePath::from_segments(&runtime_name))
            );
            assert!(
                !production
                    .modules
                    .contains_key(&ModulePath::from_segments(&proof_name))
            );
            let default_report = tala_aliases(&Resolver::new(&production)).unwrap();
            assert!(
                default_report.production.is_empty(),
                "{target}: {default_report:#?}"
            );
            let build =
                Build::from_rustc_cfg(&format!("{cfg}\nfeature=\"oracle-probes\"")).unwrap();
            let mut sources = Sources::read(&root, &build).unwrap();
            let resolver = Resolver::new(&sources);
            let mut unresolved = Vec::new();
            for module in resolver.modules() {
                for import in resolver.imports(module) {
                    let qualified =
                        import.path.segments.first().is_some_and(|root| {
                            matches!(root.as_str(), "crate" | "self" | "super")
                        });
                    if qualified && resolver.resolve_path(module, &import.path).is_empty() {
                        unresolved.push((
                            module.segments().join("::"),
                            import.path.segments.join("::"),
                        ));
                    }
                }
            }
            assert!(
                unresolved.is_empty(),
                "{target} has unresolved local imports: {unresolved:#?}"
            );
            let report = tala_aliases(&resolver).unwrap();
            assert!(
                report.production.is_empty(),
                "{target} production: {:#?}",
                report.production
            );
            assert!(
                report.proof.is_empty(),
                "{target} oracle bridges: {:#?}",
                report.proof
            );

            for module in [runtime_name, proof_name] {
                sources
                    .modules
                    .get_mut(&ModulePath::from_segments(&module))
                    .unwrap()
                    .items
                    .push(parse_quote!(
                        type SentinelOwner = fn(&mut super::super::GraphArena);
                    ));
            }
            let injected = tala_aliases(&Resolver::new(&sources)).unwrap();
            assert_eq!(injected.production.len(), 1, "{target}: {injected:#?}");
            assert_eq!(injected.proof.len(), 1, "{target}: {injected:#?}");
            for violation in injected.production.iter().chain(&injected.proof) {
                assert_eq!(violation.binding, "SentinelOwner");
                assert_eq!(violation.kind, AliasViolationKind::TypeAlias);
                assert_eq!(violation.origin.name, "GraphArena");
                assert_eq!(
                    tala_symbol_package(&violation.origin),
                    Some(Package::LayoutGraph)
                );
            }
        }
    }

    #[test]
    fn retains_graph_record_ownership_inside_the_proximity_stage() {
        let sources = Sources::parse(
            r#"
            pub mod layout_graph {
                pub mod source_views {
                    pub mod herds {
                        pub enum HerdOrientation { Side }
                        pub struct HerdAssignment(pub HerdOrientation);
                        pub fn assign_herds() {}
                    }
                    pub mod packing {
                        type Herd = super::herds::HerdAssignment;
                    }
                }
            }
        "#,
            &Build::default(),
        )
        .unwrap();
        let resolver = Resolver::new(&sources);
        let report = tala_aliases(&resolver).unwrap();
        assert_eq!(report.production.len(), 1);
        let origin = &report.production[0].origin;
        assert_eq!(tala_package(&origin.module), Some(Package::Proximity));
        assert_eq!(tala_symbol_package(origin), Some(Package::LayoutGraph));
    }

    #[test]
    fn rejects_unclassified_modules_instead_of_skipping_new_stage_code() {
        let sources = Sources::parse(
            "mod unexpected_algorithm { fn marker() {} }",
            &Build::default(),
        )
        .unwrap();
        let error = tala_aliases(&Resolver::new(&sources)).unwrap_err();
        assert_eq!(
            error.0,
            [ModulePath::from_segments(&["unexpected_algorithm"])]
        );
    }
}

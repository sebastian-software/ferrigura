// SPDX-License-Identifier: MIT

use std::path::Path;

use syn::parse_quote;
use tala_architecture::{
    AliasViolationKind as Violation, Build, ModulePath, Owner, Resolver, Sources, SymbolKind,
    aliases,
};

fn owner(path: &ModulePath) -> Owner<'static> {
    match path.segments().first().map(String::as_str) {
        Some("model") => Owner::Graph,
        Some("grouping") => Owner::Algorithm("grouping"),
        Some("routing") => Owner::Algorithm("routing"),
        _ => Owner::Other,
    }
}

#[test]
fn accepts_named_imports_nominal_types_wrappers_and_constants() {
    let sources = Sources::parse(
        r#"
        pub mod model {
            pub struct Node;
            pub fn make() -> Node { Node }
            pub const MAX_NODES: usize = 42;
        }
        pub mod grouping {
            use crate::model::{self as graph, Node as Imported};
            pub use crate::model::MAX_NODES as MAX_RECORDS;
            struct Local { value: Imported }
            fn make() -> graph::Node { graph::make() }
            const MAX_EDGES: usize = graph::MAX_NODES;
            type Generic<Imported> = Option<Imported>;

            mod implementation { pub(crate) struct Local; }
            pub(crate) use self::implementation::Local as Shared;
        }
    "#,
        &Build::default(),
    )
    .unwrap();
    let resolver = Resolver::new(&sources);
    assert_eq!(aliases(&resolver, owner), []);
}

#[test]
fn resolves_nested_callable_aliases_forwarded_items_and_rust_reexports() {
    let sources = Sources::parse(
        r#"
        extern crate self as engine;

        pub mod model {
            pub struct Node;
            pub struct Edge;
            pub fn make() -> Node { Node }
            pub mod private {
                pub(crate) struct Annotation;
            }
        }

        pub mod routing { pub struct Bounds; }

        pub mod bridge {
            pub mod values {
                pub use ::engine::model::{self as graph, make as factory};
                pub use crate::routing::Bounds as RouteBounds;
            }
            pub mod outward {
                pub use super::values::*;
            }
        }

        pub mod grouping {
            use crate::{bridge::{outward as facade}, self as local};
            use self::facade::{graph::{Node as Imported, Edge}, RouteBounds};
            use facade::factory as make;

            type Callback<'a> = &'a mut dyn FnMut(&mut Imported) -> Option<Vec<Edge>>;
            type Bare = for<'a> fn(&'a self::Edge) -> ();
            type FromOtherAlgorithm = Option<RouteBounds>;
            static FORWARDED: fn() -> Imported = (make as fn() -> Imported);
            pub use local::bridge::outward::factory as Exported;
            pub(crate) use self::facade::graph::private::Annotation as Exposed;

            mod inner {
                type Indirect = Vec<super::Imported>;
            }
        }
    "#,
        &Build::default(),
    )
    .unwrap();
    let resolver = Resolver::new(&sources);
    let rows = aliases(&resolver, owner);
    let observed: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.binding.as_str(),
                row.kind,
                row.origin.module.segments().join("::"),
                row.origin.name.as_str(),
            )
        })
        .collect();
    assert_eq!(
        observed,
        [
            ("Callback", Violation::TypeAlias, "model".into(), "Node"),
            ("Bare", Violation::TypeAlias, "model".into(), "Edge"),
            (
                "FromOtherAlgorithm",
                Violation::TypeAlias,
                "routing".into(),
                "Bounds"
            ),
            (
                "FORWARDED",
                Violation::StaticForwarder,
                "model".into(),
                "make"
            ),
            ("Exported", Violation::Reexport, "model".into(), "make"),
            (
                "Exposed",
                Violation::Reexport,
                "model::private".into(),
                "Annotation"
            ),
            ("Indirect", Violation::TypeAlias, "model".into(), "Node"),
        ]
    );
    assert!(rows.iter().all(|row| row.line > 20));
}

#[test]
fn recognizes_foreign_glob_without_attributing_shadowed_local_types() {
    let sources = Sources::parse(
        r#"
        pub mod model { pub struct Node; pub struct Edge; }
        pub mod grouping {
            use crate::model::*;
            struct Node;
            type Local = Node;
            type Foreign = Option<Edge>;
        }
    "#,
        &Build::default(),
    )
    .unwrap();
    let rows = aliases(&Resolver::new(&sources), owner);
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (&*rows[0].binding, rows[0].kind),
        ("*", Violation::GlobImport)
    );
    assert_eq!(
        (&*rows[1].binding, rows[1].kind),
        ("Foreign", Violation::TypeAlias)
    );
    assert_eq!(rows[1].origin.name, "Edge");
}

#[test]
fn follows_transitive_globs_without_looping_or_leaking_private_bindings() {
    let sources = Sources::parse(
        r#"
        pub mod model { pub struct Record; }
        pub mod facades {
            pub mod left {
                pub use super::right::*;
                pub use crate::model::Record;
                type Private = crate::model::Record;
                pub(in crate::facades) type Restricted = crate::model::Record;
                mod inside {
                    use super::*;
                    type Imported = Private;
                }
            }
            pub mod right { pub use super::left::*; }
        }
        pub mod grouping {
            use crate::facades::right::Record as Linked;
        }
    "#,
        &Build::default(),
    )
    .unwrap();
    let resolver = Resolver::new(&sources);
    let grouping = ModulePath::from_segments(&["grouping"]);
    let inside = ModulePath::from_segments(&["facades", "left", "inside"]);
    let target = |path| resolver.resolve(&grouping, &path);
    let canonical = target(parse_quote!(Linked)).into_iter().next().unwrap();
    assert_eq!(canonical.module, ModulePath::from_segments(&["model"]));
    assert_eq!(canonical.kind, SymbolKind::Type);
    assert!(target(parse_quote!(crate::facades::right::Missing)).is_empty());
    assert!(target(parse_quote!(crate::facades::left::Restricted)).is_empty());
    assert!(target(parse_quote!(crate::facades::right::Private)).is_empty());
    assert_eq!(resolver.resolve(&inside, &parse_quote!(Private)).len(), 1);
}

#[test]
fn applies_target_cfg_before_resolving_names() {
    let text = r#"
        pub mod model { pub struct Frame; }
        pub mod grouping {
            #[cfg(target_arch = "aarch64")]
            use crate::model::Frame as Selected;
            #[cfg(not(target_arch = "aarch64"))]
            struct Selected;

            #[cfg_attr(not(target_arch = "aarch64"), cfg(test))]
            type Proxy = Selected;
            #[cfg(any(test, all(target_arch = "x86_64", feature = "sample")))]
            pub use crate::model::Frame as Extra;
        }
    "#;
    for (flags, expected) in [
        ("target_arch=\"aarch64\"", "Proxy"),
        ("target_arch=\"x86_64\"\nfeature=\"sample\"", "Extra"),
    ] {
        let config = Build::from_rustc_cfg(flags).unwrap();
        let sources = Sources::parse(text, &config).unwrap();
        let rows = aliases(&Resolver::new(&sources), owner);
        assert_eq!(rows.len(), 1, "{flags}");
        assert_eq!(rows[0].binding, expected);
    }
}

#[test]
fn loads_real_tala_module_tree_and_resolves_the_live_graph_routes() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/ferrigura-tala/src/lib.rs");
    for arch in ["aarch64", "x86_64"] {
        let config = Build::from_rustc_cfg(&format!("target_arch=\"{arch}\"")).unwrap();
        let sources = Sources::read(&root, &config).unwrap();
        let resolver = Resolver::new(&sources);
        assert!(resolver.modules().count() > 400);
        let graph = ModulePath::from_segments(&["layout_graph", "source_views"]);
        let route =
            ModulePath::from_segments(&["layout_graph", "source_views", "route_stage", "graph"]);
        let codec =
            ModulePath::from_segments(&["layout_graph", "source_views", "graph_json", "decode"]);
        assert_eq!(
            resolver
                .resolve(&route, &parse_quote!(GraphArena))
                .into_iter()
                .next()
                .unwrap()
                .module,
            graph
        );
        let appearance = resolver
            .resolve(&codec, &parse_quote!(Appearance))
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(
            appearance.module,
            ModulePath::from_segments(&["layout_graph", "edge_appearance"])
        );
        assert_eq!(appearance.kind, SymbolKind::Type);
        assert!(!resolver.modules().any(|path| {
            path.segments()
                .last()
                .is_some_and(|name| name == "hierarchy_tests")
        }));
    }
}

#[test]
fn resolves_variants_from_enum_globs_and_namespaced_reexports() {
    let sources = Sources::parse(
        r#"
        pub mod model { pub enum Shape { Square, Oval } }
        pub mod grouping {
            use crate::model::Shape::*;
            static OWNED: crate::model::Shape = Square;
            pub use crate::model::Shape::Oval;
        }
    "#,
        &Build::default(),
    )
    .unwrap();
    let rows = aliases(&Resolver::new(&sources), owner);
    assert_eq!(
        rows.iter()
            .map(|row| (row.kind, row.origin.kind, row.origin.name.as_str()))
            .collect::<Vec<_>>(),
        [
            (Violation::GlobImport, SymbolKind::Type, "Shape"),
            (
                Violation::StaticForwarder,
                SymbolKind::Variant,
                "Shape::Square"
            ),
            (Violation::Reexport, SymbolKind::Variant, "Shape::Oval"),
        ]
    );
}

#[test]
fn follows_explicit_source_path_in_an_inline_module() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/modules/lib.rs");
    let source = Sources::read(path, &Build::default()).unwrap();
    let resolver = Resolver::new(&source);
    let scoped = ModulePath::from_segments(&["inline", "chosen"]);
    let selected = resolver.resolve(&scoped, &parse_quote!(Selected));
    assert_eq!(
        selected.into_iter().next().unwrap().module,
        ModulePath::from_segments(&["model"])
    );
}

#[test]
fn keeps_type_and_value_shadows_separate() {
    let sources = Sources::parse(
        r#"
        pub mod model {
            pub struct Record { pub name: &'static str }
            pub fn Imported() -> usize { 0 }
            pub struct Unit;
            pub struct Tuple(usize);
        }
        pub mod grouping {
            use crate::model::{self, Record};
            use crate::model::*;
            struct Imported { value: bool }
            fn Record() -> usize { 1 }

            type Local = Imported;
            static LOCAL: fn() -> usize = Record;
            static FORWARD: fn() -> usize = Imported;
            static UNIT: model::Unit = Unit;
        }
    "#,
        &Build::default(),
    )
    .unwrap();
    let resolver = Resolver::new(&sources);
    let rows = aliases(&resolver, owner);
    assert_eq!(
        rows.iter()
            .map(|row| (row.binding.as_str(), row.kind))
            .collect::<Vec<_>>(),
        [
            ("*", Violation::GlobImport),
            ("FORWARD", Violation::StaticForwarder),
            ("UNIT", Violation::StaticForwarder),
        ]
    );
    let grouping = ModulePath::from_segments(&["grouping"]);
    let resolved = resolver.resolve(&grouping, &parse_quote!(Tuple));
    assert_eq!(
        resolved.into_iter().map(|def| def.kind).collect::<Vec<_>>(),
        [SymbolKind::Type]
    );
}

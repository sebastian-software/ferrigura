// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};

use syn::{Item, UseTree, Visibility};

use crate::Sources;

#[derive(Clone, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct ModulePath(Vec<String>);

impl ModulePath {
    pub fn root() -> Self {
        Self::default()
    }

    pub fn from_segments(segments: &[&str]) -> Self {
        Self(segments.iter().map(|segment| (*segment).into()).collect())
    }

    pub fn segments(&self) -> &[String] {
        &self.0
    }

    pub(crate) fn child(&self, name: &str) -> Self {
        let mut child = self.clone();
        child.0.push(name.into());
        child
    }

    fn parent(&self) -> Option<Self> {
        let mut parent = self.clone();
        parent.0.pop()?;
        Some(parent)
    }

    fn module_definition(&self) -> Definition {
        Definition {
            module: self.clone(),
            name: self.0.last().cloned().unwrap_or_else(|| "crate".into()),
            kind: SymbolKind::Module,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SymbolKind {
    Module,
    Type,
    Alias,
    Trait,
    Function,
    Constructor,
    Variant,
    AssociatedItem,
    Static,
    Constant,
    Macro,
    External,
}

impl SymbolKind {
    pub(crate) fn is_type(self) -> bool {
        matches!(
            self,
            Self::Type | Self::Alias | Self::Trait | Self::AssociatedItem
        )
    }

    pub(crate) fn is_value(self) -> bool {
        matches!(
            self,
            Self::Function
                | Self::Constructor
                | Self::Variant
                | Self::Static
                | Self::Constant
                | Self::AssociatedItem
        )
    }

    fn namespace(self) -> Namespace {
        match self {
            Self::Module | Self::Type | Self::Alias | Self::Trait | Self::AssociatedItem => {
                Namespace::Type
            }
            Self::Function | Self::Constructor | Self::Variant | Self::Static | Self::Constant => {
                Namespace::Value
            }
            Self::Macro => Namespace::Macro,
            Self::External => Namespace::Type,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Namespace {
    Type,
    Value,
    Macro,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Definition {
    pub module: ModulePath,
    pub name: String,
    pub kind: SymbolKind,
}

#[derive(Clone)]
pub(crate) struct Path {
    pub(crate) segments: Vec<String>,
    external: bool,
}

impl Path {
    pub(crate) fn from_syn(path: &syn::Path) -> Self {
        Self {
            segments: path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect(),
            external: path.leading_colon.is_some(),
        }
    }
}

pub(crate) struct Import {
    pub(crate) path: Path,
    pub(crate) binding: Option<String>,
    pub(crate) outward: bool,
    pub(crate) line: usize,
    visible_from: ModulePath,
}

impl Import {
    pub(crate) fn of(item: &syn::ItemUse, module: &ModulePath) -> Vec<Self> {
        use syn::spanned::Spanned;

        fn flatten(
            imports: &mut Vec<Import>,
            prefix: &mut Vec<String>,
            item: &UseTree,
            metadata: (bool, bool, &ModulePath),
        ) {
            match item {
                UseTree::Path(path) => {
                    prefix.push(path.ident.to_string());
                    flatten(imports, prefix, &path.tree, metadata);
                    prefix.pop();
                }
                UseTree::Group(group) => {
                    for child in &group.items {
                        flatten(imports, prefix, child, metadata);
                    }
                }
                _ => {
                    let mut segments = prefix.clone();
                    let binding = match item {
                        UseTree::Name(entry) => {
                            let name = entry.ident.to_string();
                            if name != "self" || segments.is_empty() {
                                segments.push(name);
                            }
                            segments.last().cloned()
                        }
                        UseTree::Rename(entry) => {
                            let name = entry.ident.to_string();
                            if name != "self" || segments.is_empty() {
                                segments.push(name);
                            }
                            Some(entry.rename.to_string())
                        }
                        UseTree::Glob(_) => None,
                        _ => unreachable!("paths and groups are handled before leaves"),
                    };
                    imports.push(Import {
                        path: Path {
                            segments,
                            external: metadata.0,
                        },
                        binding,
                        outward: metadata.1,
                        visible_from: metadata.2.clone(),
                        line: item.span().start().line,
                    });
                }
            }
        }

        let outward = match &item.vis {
            Visibility::Inherited => false,
            Visibility::Public(_) => true,
            Visibility::Restricted(restriction) => !restriction.path.is_ident("self"),
        };
        let visible_from = visibility_scope(module, &item.vis);
        let mut imports = Vec::new();
        flatten(
            &mut imports,
            &mut Vec::new(),
            &item.tree,
            (item.leading_colon.is_some(), outward, &visible_from),
        );
        imports
    }
}

#[derive(Default)]
struct Scope {
    definitions: BTreeMap<String, Vec<(Definition, ModulePath)>>,
    imports: Vec<Import>,
    named_imports: BTreeMap<String, Vec<usize>>,
    globs: Vec<usize>,
}

impl Scope {
    fn new(path: &ModulePath, items: &[Item]) -> Self {
        let mut scope = Self::default();
        for item in items {
            if let Item::Use(item) = item {
                for import in Import::of(item, path) {
                    let index = scope.imports.len();
                    match &import.binding {
                        Some(name) if name != "_" => {
                            scope
                                .named_imports
                                .entry(name.clone())
                                .or_default()
                                .push(index);
                        }
                        None => scope.globs.push(index),
                        _ => {}
                    }
                    scope.imports.push(import);
                }
                continue;
            }
            // This is the crate's Rust 2018+ absolute path alias, not a dependency.
            if let Item::ExternCrate(item) = item
                && item.ident == "self"
                && let Some((_, alias)) = &item.rename
            {
                scope
                    .definitions
                    .entry(alias.to_string())
                    .or_default()
                    .push((ModulePath::root().module_definition(), ModulePath::root()));
                continue;
            }
            let Some((name, kind, visibility)) = item_definition(item) else {
                continue;
            };
            let name = name.to_string();
            let definition = if kind == SymbolKind::Module {
                path.child(&name).module_definition()
            } else {
                Definition {
                    module: path.clone(),
                    name: name.clone(),
                    kind,
                }
            };
            let visible_from = visibility_scope(path, visibility.unwrap_or(&Visibility::Inherited));
            let definitions = scope.definitions.entry(name).or_default();
            if let Item::Struct(item) = item
                && !matches!(item.fields, syn::Fields::Named(_))
            {
                // Unit and tuple structs also bind a value constructor. Tuple
                // fields can restrict that value even when the type is public.
                let constructor_scope = item
                    .fields
                    .iter()
                    .map(|field| visibility_scope(path, &field.vis))
                    .chain(std::iter::once(visible_from.clone()))
                    .max_by_key(|boundary| boundary.0.len())
                    .unwrap();
                let constructor = Definition {
                    kind: SymbolKind::Constructor,
                    ..definition.clone()
                };
                definitions.push((constructor, constructor_scope));
            }
            definitions.push((definition, visible_from));
        }
        scope
    }
}

fn visibility_scope(module: &ModulePath, visibility: &Visibility) -> ModulePath {
    let Visibility::Restricted(restriction) = visibility else {
        return if matches!(visibility, Visibility::Inherited) {
            module.clone()
        } else {
            ModulePath::root()
        };
    };
    let mut parts = restriction
        .path
        .segments
        .iter()
        .map(|part| part.ident.to_string())
        .peekable();
    let mut boundary = if parts.peek().is_some_and(|part| part == "crate") {
        parts.next();
        ModulePath::root()
    } else {
        module.clone()
    };
    for part in parts {
        match part.as_str() {
            "self" => {}
            "super" => boundary = boundary.parent().unwrap_or_default(),
            _ => boundary = boundary.child(&part),
        }
    }
    boundary
}

fn can_see(requester: &ModulePath, visible_from: &ModulePath) -> bool {
    requester.0.starts_with(&visible_from.0)
}

fn item_definition(item: &Item) -> Option<(&syn::Ident, SymbolKind, Option<&Visibility>)> {
    use SymbolKind::*;
    Some(match item {
        Item::Mod(item) => (&item.ident, Module, Some(&item.vis)),
        Item::Struct(item) => (&item.ident, Type, Some(&item.vis)),
        Item::Enum(item) => (&item.ident, Type, Some(&item.vis)),
        Item::Union(item) => (&item.ident, Type, Some(&item.vis)),
        Item::Type(item) => (&item.ident, Alias, Some(&item.vis)),
        Item::Trait(item) => (&item.ident, Trait, Some(&item.vis)),
        Item::TraitAlias(item) => (&item.ident, Alias, Some(&item.vis)),
        Item::Fn(item) => (&item.sig.ident, Function, Some(&item.vis)),
        Item::Static(item) => (&item.ident, Static, Some(&item.vis)),
        Item::Const(item) => (&item.ident, Constant, Some(&item.vis)),
        Item::Macro(item) => (item.ident.as_ref()?, Macro, None),
        _ => return None,
    })
}

pub struct Resolver<'a> {
    pub(crate) sources: &'a Sources,
    scopes: BTreeMap<ModulePath, Scope>,
}

type Active = BTreeSet<(ModulePath, String, ModulePath)>;
type Found = BTreeSet<Binding>;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Binding {
    definition: Definition,
    visible_from: ModulePath,
}

impl Binding {
    fn external(path: &[String]) -> Self {
        Self {
            definition: Definition {
                module: ModulePath::root().child(&path[0]),
                name: path[1..].join("::"),
                kind: SymbolKind::External,
            },
            visible_from: ModulePath::root(),
        }
    }

    fn restrict(mut self, from: &ModulePath, requester: &ModulePath) -> Option<Self> {
        if can_see(from, &self.visible_from) {
            self.visible_from = from.clone();
        }
        can_see(requester, &self.visible_from).then_some(self)
    }
}

impl<'a> Resolver<'a> {
    pub fn new(sources: &'a Sources) -> Self {
        let scopes = sources
            .modules
            .iter()
            .map(|(path, module)| (path.clone(), Scope::new(path, &module.items)))
            .collect();
        Self { sources, scopes }
    }

    pub fn modules(&self) -> impl Iterator<Item = &ModulePath> {
        self.scopes.keys()
    }

    pub fn resolve(&self, scope: &ModulePath, path: &syn::Path) -> BTreeSet<Definition> {
        self.resolve_path(scope, &Path::from_syn(path))
    }

    pub(crate) fn resolve_path(&self, scope: &ModulePath, path: &Path) -> BTreeSet<Definition> {
        self.walk(scope, path, &mut Active::new())
            .into_iter()
            .map(|found| found.definition)
            .collect()
    }

    pub(crate) fn imports(&self, scope: &ModulePath) -> &[Import] {
        &self.scopes[scope].imports
    }

    fn walk(&self, scope: &ModulePath, path: &Path, active: &mut Active) -> Found {
        let mut module = scope.clone();
        let mut rest = path.segments.as_slice();
        if path.external {
            // Ordinary external crates have no local source owner. Only another
            // spelling of this crate resolves through the root's namespace.
            let Some(alias) = rest.first() else {
                return Found::new();
            };
            if is_standard_crate(alias) {
                return [Binding::external(rest)].into_iter().collect();
            }
            let root = ModulePath::root();
            let Some(scope) = self.scopes.get(&root) else {
                return Found::new();
            };
            if !scope.definitions.get(alias).is_some_and(|items| {
                items
                    .iter()
                    .any(|(item, _)| item.kind == SymbolKind::Module && item.module == root)
            }) {
                return Found::new();
            }
            module = root;
            rest = &rest[1..];
        } else {
            match rest.first().map(String::as_str) {
                Some("crate") => {
                    module = ModulePath::root();
                    rest = &rest[1..];
                }
                Some("self") => rest = &rest[1..],
                Some("super") => {
                    while rest.first().is_some_and(|part| part == "super") {
                        let Some(parent) = module.parent() else {
                            return Found::new();
                        };
                        module = parent;
                        rest = &rest[1..];
                    }
                }
                _ => {}
            }
        }
        let Some((head, tail)) = rest.split_first() else {
            return self
                .scopes
                .contains_key(&module)
                .then(|| Binding {
                    definition: module.module_definition(),
                    visible_from: ModulePath::root(),
                })
                .into_iter()
                .collect();
        };
        let found = self.lookup(&module, head, scope, active);
        if found.is_empty() && rest.len() == path.segments.len() && is_standard_crate(head) {
            return [Binding::external(rest)].into_iter().collect();
        }
        self.follow(found, tail, scope, active)
    }

    fn follow(
        &self,
        found: Found,
        tail: &[String],
        scope: &ModulePath,
        active: &mut Active,
    ) -> Found {
        let Some((head, rest)) = tail.split_first() else {
            return found;
        };
        let mut next = Found::new();
        for target in found {
            if target.definition.kind == SymbolKind::Module {
                let children = self.lookup(&target.definition.module, head, scope, active);
                next.extend(self.follow(children, rest, scope, active));
            } else if target.definition.kind == SymbolKind::External {
                let mut target = target;
                if !target.definition.name.is_empty() {
                    target.definition.name.push_str("::");
                }
                target.definition.name.push_str(&tail.join("::"));
                next.insert(target);
            } else if target.definition.kind.is_type() {
                // Rustc validates associated item paths. Where it is an enum
                // variant we can also recover its exact value binding.
                let mut target = target;
                target.definition = if rest.is_empty()
                    && let Some(variant) = self.enum_variant(&target.definition, head)
                {
                    variant
                } else {
                    Definition {
                        name: format!("{}::{}", target.definition.name, tail.join("::")),
                        kind: SymbolKind::AssociatedItem,
                        ..target.definition
                    }
                };
                next.insert(target);
            }
        }
        next
    }

    fn enum_variant(&self, definition: &Definition, name: &str) -> Option<Definition> {
        if definition.kind != SymbolKind::Type {
            return None;
        }
        let module = self.sources.modules.get(&definition.module)?;
        let has_variant = module.items.iter().any(|item| {
            let Item::Enum(item) = item else { return false };
            item.ident == definition.name
                && item.variants.iter().any(|variant| variant.ident == name)
        });
        has_variant.then(|| Definition {
            module: definition.module.clone(),
            name: format!("{}::{name}", definition.name),
            kind: SymbolKind::Variant,
        })
    }

    fn lookup(
        &self,
        module: &ModulePath,
        name: &str,
        requester: &ModulePath,
        active: &mut Active,
    ) -> Found {
        let key = (module.clone(), name.into(), requester.clone());
        if !active.insert(key.clone()) {
            return Found::new();
        }
        let found = self.scopes.get(module).map_or_else(Found::new, |scope| {
            self.lookup_local(scope, module, name, requester, active)
        });
        active.remove(&key);
        found
    }

    fn lookup_local(
        &self,
        scope: &Scope,
        module: &ModulePath,
        name: &str,
        requester: &ModulePath,
        active: &mut Active,
    ) -> Found {
        let mut explicit: Found = scope
            .definitions
            .get(name)
            .into_iter()
            .flatten()
            .filter(|(_, boundary)| can_see(requester, boundary))
            .map(|(definition, boundary)| Binding {
                definition: definition.clone(),
                visible_from: boundary.clone(),
            })
            .collect();
        for &index in scope.named_imports.get(name).into_iter().flatten() {
            let import = &scope.imports[index];
            if can_see(requester, &import.visible_from) {
                explicit.extend(
                    self.walk(module, &import.path, active)
                        .into_iter()
                        .filter_map(|found| found.restrict(&import.visible_from, requester)),
                );
            }
        }

        let mut from_globs = Found::new();
        for &index in &scope.globs {
            let import = &scope.imports[index];
            if !can_see(requester, &import.visible_from) {
                continue;
            }
            for target in self.walk(module, &import.path, active) {
                if target.definition.kind == SymbolKind::Module {
                    from_globs.extend(
                        self.lookup(&target.definition.module, name, module, active)
                            .into_iter()
                            .filter_map(|found| found.restrict(&import.visible_from, requester)),
                    );
                } else if let Some(variant) = self.enum_variant(&target.definition, name) {
                    let variant = Binding {
                        definition: variant,
                        visible_from: target.visible_from,
                    };
                    from_globs.extend(variant.restrict(&import.visible_from, requester));
                }
            }
        }
        from_globs.retain(|candidate| {
            !explicit.iter().any(|definition| {
                definition.definition.kind.namespace() == candidate.definition.kind.namespace()
            })
        });
        explicit.extend(from_globs);
        explicit
    }
}

fn is_standard_crate(name: &str) -> bool {
    matches!(name, "std" | "core" | "alloc")
}

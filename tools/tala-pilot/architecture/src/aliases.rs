// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;
use std::path::PathBuf;

use syn::{
    Expr, GenericParam, Generics, Item,
    spanned::Spanned,
    visit::{self, Visit},
};

use crate::{Definition, ModulePath, Resolver, SymbolKind};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Owner<'a> {
    Graph,
    Algorithm(&'a str),
    Other,
}

impl Owner<'_> {
    fn foreign_to(self, source: Self) -> bool {
        self != Self::Other && self != source
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum AliasViolationKind {
    TypeAlias,
    StaticForwarder,
    Reexport,
    GlobImport,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AliasViolation {
    pub file: PathBuf,
    pub line: usize,
    pub scope: ModulePath,
    /// The new binding, or `*` when the declaration imports many names.
    pub binding: String,
    pub kind: AliasViolationKind,
    pub origin: Definition,
}

/// Reports transparent aliases, direct static forwarding and imports that
/// expose the identity of a foreign graph or algorithm symbol. A real function
/// or nominal type is a local declaration even when it uses a foreign type.
pub fn aliases<'owner>(
    resolver: &Resolver<'_>,
    owner: impl Fn(&ModulePath) -> Owner<'owner>,
) -> Vec<AliasViolation> {
    aliases_using(resolver, &owner, |definition| owner(&definition.module))
}

pub(crate) fn aliases_using<'owner>(
    resolver: &Resolver<'_>,
    module_owner: impl Fn(&ModulePath) -> Owner<'owner>,
    symbol_owner: impl Fn(&Definition) -> Owner<'owner>,
) -> Vec<AliasViolation> {
    use AliasViolationKind::*;

    let mut violations = Vec::new();
    for (path, module) in &resolver.sources.modules {
        let source = module_owner(path);
        if !matches!(source, Owner::Algorithm(_)) {
            continue;
        }
        let foreign = |definition: &Definition| {
            definition.kind != SymbolKind::External && symbol_owner(definition).foreign_to(source)
        };
        let mut record = |line, name, kind, origin| {
            violations.push(AliasViolation {
                file: module.file.clone(),
                line,
                scope: path.clone(),
                binding: name,
                kind,
                origin,
            });
        };

        for import in resolver.imports(path) {
            let (kind, name) = match &import.binding {
                None => (GlobImport, "*".into()),
                Some(name) if import.outward && name != "_" => (Reexport, name.clone()),
                Some(_) => continue,
            };
            for origin in resolver.resolve_path(path, &import.path) {
                if foreign(&origin)
                    && (kind == GlobImport
                        || !matches!(
                            origin.kind,
                            SymbolKind::Constant | SymbolKind::Macro | SymbolKind::Constructor
                        ))
                {
                    record(import.line, name.clone(), kind, origin);
                }
            }
        }

        for item in &module.items {
            match item {
                Item::Type(alias) => {
                    let origin = {
                        let mut visitor =
                            TypeOrigins::new(resolver, path, &alias.generics, &foreign);
                        visitor.visit_type(&alias.ty);
                        visitor.origin
                    };
                    if let Some(origin) = origin {
                        record(
                            alias.ident.span().start().line,
                            alias.ident.to_string(),
                            TypeAlias,
                            origin,
                        );
                    }
                }
                Item::TraitAlias(alias) => {
                    let mut visitor = TypeOrigins::new(resolver, path, &alias.generics, &foreign);
                    for bound in &alias.bounds {
                        visitor.visit_type_param_bound(bound);
                    }
                    if let Some(origin) = visitor.origin {
                        record(
                            alias.ident.span().start().line,
                            alias.ident.to_string(),
                            TypeAlias,
                            origin,
                        );
                    }
                }
                Item::Static(value) => {
                    if let Some(target) = forwarded_path(&value.expr)
                        && let Some(origin) = resolver
                            .resolve(path, target)
                            .into_iter()
                            .find(|definition| foreign(definition) && definition.kind.is_value())
                    {
                        record(
                            value.expr.span().start().line,
                            value.ident.to_string(),
                            StaticForwarder,
                            origin,
                        );
                    }
                }
                _ => {}
            }
        }
    }
    violations.sort();
    violations
}

struct TypeOrigins<'a, 'source, F> {
    resolver: &'a Resolver<'source>,
    scope: &'a ModulePath,
    generics: BTreeSet<String>,
    foreign: &'a F,
    origin: Option<Definition>,
}

impl<'a, 'source, F> TypeOrigins<'a, 'source, F> {
    fn new(
        resolver: &'a Resolver<'source>,
        scope: &'a ModulePath,
        generics: &Generics,
        foreign: &'a F,
    ) -> Self {
        let generics = generics
            .params
            .iter()
            .filter_map(|parameter| match parameter {
                GenericParam::Type(parameter) => Some(parameter.ident.to_string()),
                GenericParam::Const(parameter) => Some(parameter.ident.to_string()),
                GenericParam::Lifetime(_) => None,
            })
            .collect();
        Self {
            resolver,
            scope,
            generics,
            foreign,
            origin: None,
        }
    }
}

impl<F: Fn(&Definition) -> bool> TypeOrigins<'_, '_, F> {
    fn consider(&mut self, path: &syn::Path, namespace: impl Fn(SymbolKind) -> bool) {
        if self.origin.is_some()
            || path
                .segments
                .first()
                .is_some_and(|segment| self.generics.contains(&segment.ident.to_string()))
        {
            return;
        }
        self.origin = self
            .resolver
            .resolve(self.scope, path)
            .into_iter()
            .find(|definition| namespace(definition.kind) && (self.foreign)(definition));
    }
}

impl<'ast, F: Fn(&Definition) -> bool> Visit<'ast> for TypeOrigins<'_, '_, F> {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.consider(path, SymbolKind::is_type);
        visit::visit_path(self, path);
    }

    fn visit_expr_path(&mut self, expression: &'ast syn::ExprPath) {
        self.consider(&expression.path, SymbolKind::is_value);
        if let Some(qself) = &expression.qself {
            self.visit_qself(qself);
        }
        for segment in &expression.path.segments {
            self.visit_path_arguments(&segment.arguments);
        }
    }
}

fn forwarded_path(expression: &Expr) -> Option<&syn::Path> {
    match expression {
        Expr::Path(expression) => Some(&expression.path),
        Expr::Paren(expression) => forwarded_path(&expression.expr),
        Expr::Group(expression) => forwarded_path(&expression.expr),
        Expr::Cast(expression) => forwarded_path(&expression.expr),
        Expr::Field(expression) => forwarded_path(&expression.base),
        Expr::Index(expression) => forwarded_path(&expression.expr),
        Expr::Unary(expression) if matches!(expression.op, syn::UnOp::Deref(_)) => {
            forwarded_path(&expression.expr)
        }
        _ => None,
    }
}

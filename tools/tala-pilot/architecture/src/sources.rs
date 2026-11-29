// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, ExprLit, Item, Lit, Meta, Token};

use crate::resolution::ModulePath;

type LoadResult<T> = Result<T, Box<dyn Error>>;

/// The flag and key-value pairs printed by `rustc --print cfg`.
#[derive(Default)]
pub struct Build(BTreeSet<(String, Option<String>)>);

impl Build {
    pub fn from_rustc_cfg(lines: &str) -> LoadResult<Self> {
        let flags = lines
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| match syn::parse_str::<Meta>(line)? {
                Meta::Path(path) => Ok((identifier(&path)?, None)),
                Meta::NameValue(setting) => {
                    Ok((identifier(&setting.path)?, Some(string(&setting.value)?)))
                }
                _ => Err(io::Error::other(format!("invalid rustc cfg: {line}")).into()),
            })
            .collect::<LoadResult<_>>()?;
        Ok(Self(flags))
    }

    fn accepts(&self, condition: &Meta) -> LoadResult<bool> {
        match condition {
            Meta::Path(path) => Ok(self.0.contains(&(identifier(path)?, None))),
            Meta::NameValue(setting) => Ok(self
                .0
                .contains(&(identifier(&setting.path)?, Some(string(&setting.value)?)))),
            Meta::List(list) => {
                let name = identifier(&list.path)?;
                let entries =
                    list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
                let values = entries
                    .iter()
                    .map(|entry| self.accepts(entry))
                    .collect::<LoadResult<Vec<_>>>()?;
                match name.as_str() {
                    "all" => Ok(values.into_iter().all(|value| value)),
                    "any" => Ok(values.into_iter().any(|value| value)),
                    "not" if values.len() == 1 => Ok(!values[0]),
                    _ => Err(io::Error::other(format!("unsupported cfg predicate {name}")).into()),
                }
            }
        }
    }

    fn attributes(&self, attrs: &[Attribute]) -> LoadResult<Vec<Meta>> {
        let mut enabled = Vec::new();
        for attr in attrs {
            self.expand_attribute(&attr.meta, &mut enabled)?;
        }
        Ok(enabled)
    }

    fn expand_attribute(&self, attr: &Meta, output: &mut Vec<Meta>) -> LoadResult<()> {
        if let Meta::List(list) = attr
            && list.path.is_ident("cfg_attr")
        {
            let entries = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
            let mut entries = entries.iter();
            let condition = entries
                .next()
                .ok_or_else(|| io::Error::other("cfg_attr requires a predicate"))?;
            if self.accepts(condition)? {
                for entry in entries {
                    self.expand_attribute(entry, output)?;
                }
            }
        } else {
            output.push(attr.clone());
        }
        Ok(())
    }

    fn enabled(&self, attrs: &[Meta]) -> LoadResult<bool> {
        for attr in attrs {
            if let Meta::List(list) = attr
                && list.path.is_ident("cfg")
                && !self.accepts(&list.parse_args::<Meta>()?)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

fn identifier(path: &syn::Path) -> LoadResult<String> {
    path.get_ident()
        .map(ToString::to_string)
        .ok_or_else(|| io::Error::other("expected a cfg identifier").into())
}

fn string(expression: &Expr) -> LoadResult<String> {
    match expression {
        Expr::Lit(ExprLit {
            lit: Lit::Str(value),
            ..
        }) => Ok(value.value()),
        _ => Err(io::Error::other("expected a string literal").into()),
    }
}

pub struct Sources {
    pub(crate) modules: BTreeMap<ModulePath, Module>,
}

pub(crate) struct Module {
    pub(crate) file: PathBuf,
    pub(crate) items: Vec<Item>,
}

struct Location {
    file: PathBuf,
    module_dir: PathBuf,
    path_attr_dir: PathBuf,
}

impl Location {
    fn from_file(file: PathBuf, module_dir: PathBuf) -> Self {
        let path_attr_dir = file.parent().unwrap_or(Path::new("")).to_owned();
        Self {
            file,
            module_dir,
            path_attr_dir,
        }
    }

    fn inline_child(&self, name: &str) -> Self {
        let module_dir = self.module_dir.join(name);
        Self {
            file: self.file.clone(),
            path_attr_dir: module_dir.clone(),
            module_dir,
        }
    }

    fn file_child(&self, name: &str, attrs: &[Meta]) -> LoadResult<Self> {
        for attr in attrs {
            if let Meta::NameValue(setting) = attr
                && setting.path.is_ident("path")
            {
                let file = self.path_attr_dir.join(string(&setting.value)?);
                let module_dir = file.parent().unwrap().to_owned();
                return Ok(Self::from_file(file, module_dir));
            }
        }

        let flat = self.module_dir.join(format!("{name}.rs"));
        let module_dir = self.module_dir.join(name);
        let nested = module_dir.join("mod.rs");
        let file = match (flat.is_file(), nested.is_file()) {
            (true, false) => flat,
            (false, true) => nested,
            (false, false) => {
                return Err(io::Error::other(format!(
                    "module {name} in {} has no source at {} or {}",
                    self.file.display(),
                    flat.display(),
                    nested.display(),
                ))
                .into());
            }
            (true, true) => {
                return Err(io::Error::other(format!(
                    "module {name} has both {} and {}",
                    flat.display(),
                    nested.display(),
                ))
                .into());
            }
        };
        Ok(Self::from_file(file, module_dir))
    }
}

impl Sources {
    pub fn read(crate_root: impl AsRef<Path>, build: &Build) -> LoadResult<Self> {
        let crate_root = crate_root.as_ref();
        let mut result = Self {
            modules: BTreeMap::new(),
        };
        let module_dir = crate_root.parent().unwrap_or(Path::new("")).to_owned();
        result.add_file(
            ModulePath::root(),
            Location::from_file(crate_root.to_owned(), module_dir),
            build,
        )?;
        Ok(result)
    }

    /// Loads a standalone crate with inline modules for ownership fixtures.
    pub fn parse(text: &str, build: &Build) -> LoadResult<Self> {
        let mut result = Self {
            modules: BTreeMap::new(),
        };
        let parsed = syn::parse_file(text)?;
        if build.enabled(&build.attributes(&parsed.attrs)?)? {
            result.add_module(
                ModulePath::root(),
                Location::from_file("lib.rs".into(), PathBuf::new()),
                parsed.items,
                build,
            )?;
        }
        Ok(result)
    }

    fn add_file(&mut self, path: ModulePath, location: Location, build: &Build) -> LoadResult<()> {
        let input = fs::read_to_string(&location.file)?;
        let file = syn::parse_file(&input)
            .map_err(|error| io::Error::other(format!("{}: {error}", location.file.display())))?;
        if build.enabled(&build.attributes(&file.attrs)?)? {
            self.add_module(path, location, file.items, build)?;
        }
        Ok(())
    }

    fn add_module(
        &mut self,
        path: ModulePath,
        location: Location,
        items: Vec<Item>,
        build: &Build,
    ) -> LoadResult<()> {
        let mut active = Vec::new();
        for mut item in items {
            let attrs = build.attributes(item_attributes(&item))?;
            if !build.enabled(&attrs)? {
                continue;
            }
            if let Item::Mod(child) = &mut item {
                let name = child.ident.to_string();
                let child_path = path.child(&name);
                if let Some((_, contents)) = child.content.take() {
                    self.add_module(child_path, location.inline_child(&name), contents, build)?;
                } else {
                    self.add_file(
                        child_path.clone(),
                        location.file_child(&name, &attrs)?,
                        build,
                    )?;
                    if !self.modules.contains_key(&child_path) {
                        continue;
                    }
                }
            }
            active.push(item);
        }
        self.modules.insert(
            path,
            Module {
                file: location.file,
                items: active,
            },
        );
        Ok(())
    }
}

fn item_attributes(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(value) => &value.attrs,
        Item::Enum(value) => &value.attrs,
        Item::ExternCrate(value) => &value.attrs,
        Item::Fn(value) => &value.attrs,
        Item::Macro(value) => &value.attrs,
        Item::Mod(value) => &value.attrs,
        Item::Static(value) => &value.attrs,
        Item::Struct(value) => &value.attrs,
        Item::Trait(value) => &value.attrs,
        Item::TraitAlias(value) => &value.attrs,
        Item::Type(value) => &value.attrs,
        Item::Union(value) => &value.attrs,
        Item::Use(value) => &value.attrs,
        _ => &[],
    }
}

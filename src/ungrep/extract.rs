//! Syntax evidence, not a Rust type checker or proof of runtime effects.
#[path = "lexical.rs"]
mod lexical;
use super::types::*;
use std::collections::{BTreeMap, BTreeSet};
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

#[derive(Default, serde::Serialize)]
pub struct Catalog {
    symbols: BTreeMap<String, String>,
    fields: BTreeMap<String, BTreeMap<String, String>>,
    aliases: BTreeMap<String, BTreeMap<String, String>>,
    local_names: BTreeMap<String, BTreeSet<String>>,
    conditional_modules: BTreeSet<String>,
    test_modules: BTreeSet<String>,
    uncertain_aliases: BTreeMap<String, BTreeSet<String>>,
    glob_modules: BTreeSet<String>,
    module_origins: BTreeMap<String, BTreeSet<String>>,
    collisions: BTreeSet<String>,
    file_modules: BTreeMap<String, String>,
    file_flags: BTreeMap<String, (bool, bool)>,
    binding_gaps: BTreeMap<String, Vec<String>>,
}
pub fn module(path: &str) -> String {
    let name = path
        .strip_prefix("src/")
        .unwrap_or(path)
        .trim_end_matches(".rs");
    let mut parts: Vec<_> = name.split('/').collect();
    if parts.last() == Some(&"mod") || parts.len() == 1 && matches!(parts[0], "lib" | "main") {
        parts.pop();
    }
    if parts.is_empty() {
        "crate".into()
    } else {
        format!("crate::{}", parts.join("::"))
    }
}
fn path_text(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}
fn base_path(module: &str, path: &str) -> String {
    if path == "crate" || path.starts_with("crate::") {
        return path.into();
    }
    if let Some(rest) = path.strip_prefix("self::") {
        return format!("{module}::{rest}");
    }
    if let Some(rest) = path.strip_prefix("super::") {
        return base_path(module.rsplit_once("::").map_or("crate", |x| x.0), rest);
    }
    format!("{module}::{path}")
}
fn imports(tree: &syn::UseTree, prefix: &str, out: &mut BTreeMap<String, String>) {
    let join = |s: &str| {
        if prefix.is_empty() {
            s.into()
        } else {
            format!("{prefix}::{s}")
        }
    };
    match tree {
        syn::UseTree::Path(p) => imports(&p.tree, &join(&p.ident.to_string()), out),
        syn::UseTree::Name(n) => {
            out.insert(n.ident.to_string(), join(&n.ident.to_string()));
        }
        syn::UseTree::Rename(n) => {
            out.insert(n.rename.to_string(), join(&n.ident.to_string()));
        }
        syn::UseTree::Group(g) => {
            for item in &g.items {
                imports(item, prefix, out);
            }
        }
        syn::UseTree::Glob(_) => (),
    }
}
fn flags(attrs: &[syn::Attribute]) -> (bool, bool) {
    (
        attrs
            .iter()
            .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr")),
        attrs.iter().any(|a| {
            a.path().is_ident("test")
                || (a.path().is_ident("cfg")
                    && a.parse_args::<syn::Path>()
                        .is_ok_and(|p| p.is_ident("test")))
        }),
    )
}
/// Bind selected physical files only; never load module sources from the filesystem.
#[derive(Clone)]
struct Mount {
    parent: String,
    name: String,
    conditional: bool,
    test_only: bool,
}

fn selected_path(parent: &str, relative: &str) -> Result<String, String> {
    if relative.is_empty()
        || relative.starts_with('/')
        || relative.contains(['\\', ':'])
        || relative.chars().any(char::is_control)
    {
        return Err(
            "Ungrep module path must be a relative literal without platform prefixes".into(),
        );
    }
    let mut parts: Vec<_> = parent
        .rsplit_once('/')
        .map_or("", |p| p.0)
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in relative.split('/') {
        match part {
            "" | "." => (),
            ".." => {
                if parts.pop().is_none() {
                    return Err("Ungrep module path escapes repository-relative corpus".into());
                }
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

fn literal_module_path(item: &syn::ItemMod) -> Result<Option<String>, String> {
    let mut path = None;
    for attribute in &item.attrs {
        if attribute.path().is_ident("cfg_attr") {
            // cfg_attr can replace the source; no cfg evaluation is performed.
            return Err(
                "Ungrep external cfg_attr module binding unsupported; narrow corpus".into(),
            );
        }
        if attribute.path().is_ident("path") {
            if path.is_some() {
                return Err("Ungrep external module has multiple path attributes".into());
            }
            let syn::Meta::NameValue(meta) = &attribute.meta else {
                return Err("Ungrep module path requires a literal string".into());
            };
            let syn::Expr::Lit(expression) = &meta.value else {
                return Err("Ungrep module path requires a literal string".into());
            };
            let syn::Lit::Str(value) = &expression.lit else {
                return Err("Ungrep module path requires a literal string".into());
            };
            path = Some(value.value());
        }
    }
    Ok(path)
}

fn bind_module(
    file: &str,
    mounts: &BTreeMap<String, Mount>,
    file_flags: &BTreeMap<String, (bool, bool)>,
    bindings: &mut BTreeMap<String, String>,
    inherited: &mut BTreeMap<String, (bool, bool)>,
    visiting: &mut BTreeSet<String>,
) -> Result<(), String> {
    if bindings.contains_key(file) {
        return Ok(());
    }
    if visiting.len() >= 256 || !visiting.insert(file.into()) {
        return Err("Ungrep cyclic or excessively deep external module bindings".into());
    }
    let own = file_flags.get(file).copied().unwrap_or_default();
    let (logical, conditional, test_only) = if let Some(mount) = mounts.get(file) {
        bind_module(
            &mount.parent,
            mounts,
            file_flags,
            bindings,
            inherited,
            visiting,
        )?;
        let parent = bindings
            .get(&mount.parent)
            .ok_or("Ungrep module parent binding missing")?;
        let parent_flags = inherited.get(&mount.parent).copied().unwrap_or_default();
        (
            format!("{parent}::{}", mount.name),
            own.0 || mount.conditional || parent_flags.0,
            own.1 || mount.test_only || parent_flags.1,
        )
    } else {
        (module(file), own.0, own.1)
    };
    visiting.remove(file);
    bindings.insert(file.into(), logical);
    inherited.insert(file.into(), (conditional, test_only));
    Ok(())
}

impl Catalog {
    fn bind_files(&mut self, files: &[(String, syn::File)]) -> Result<(), String> {
        if files.len() > 256 {
            return Err("Ungrep module binding corpus exceeds 256 files".into());
        }
        let selected: BTreeSet<_> = files.iter().map(|(file, _)| file.as_str()).collect();
        if selected.len() != files.len() {
            return Err("Ungrep duplicate parsed source file".into());
        }
        let file_flags: BTreeMap<_, _> = files
            .iter()
            .map(|(file, ast)| (file.clone(), flags(&ast.attrs)))
            .collect();
        let mut mounts = BTreeMap::new();
        let mut declarations = 0;
        for (parent, ast) in files {
            for item in &ast.items {
                let syn::Item::Mod(item) = item else { continue };
                if let Some((_, items)) = &item.content {
                    fn nested_external(items: &[syn::Item]) -> bool {
                        items.iter().any(|item| {
                            if let syn::Item::Mod(module) = item {
                                module
                                    .content
                                    .as_ref()
                                    .is_none_or(|(_, items)| nested_external(items))
                            } else {
                                false
                            }
                        })
                    }
                    if nested_external(items) {
                        return Err(
                            "Ungrep external module bindings inside inline modules are unsupported"
                                .into(),
                        );
                    }
                    continue;
                }
                declarations += 1;
                if declarations > 4096 {
                    return Err("Ungrep external module declaration budget exceeded (4096)".into());
                }
                let candidates = if let Some(path) = literal_module_path(item)? {
                    vec![selected_path(parent, &path)?]
                } else {
                    let stem = parent.rsplit('/').next().unwrap_or(parent);
                    let directory = if matches!(stem, "lib.rs" | "main.rs" | "mod.rs") {
                        String::new()
                    } else {
                        format!("{}/", stem.trim_end_matches(".rs"))
                    };
                    vec![
                        selected_path(parent, &format!("{directory}{}.rs", item.ident))?,
                        selected_path(parent, &format!("{directory}{}/mod.rs", item.ident))?,
                    ]
                };
                let children: Vec<_> = candidates
                    .iter()
                    .filter(|candidate| selected.contains(candidate.as_str()))
                    .collect();
                if children.len() > 1 {
                    return Err(
                        "Ungrep external module has multiple selected source candidates".into(),
                    );
                }
                let Some(child) = children.first() else {
                    self.binding_gaps
                        .entry(parent.clone())
                        .or_default()
                        .push(format!(
                            "{parent}: external module {} has no source in selected parsed corpus",
                            item.ident
                        ));
                    continue;
                };
                let (conditional, test_only) = flags(&item.attrs);
                if mounts
                    .insert(
                        (*child).clone(),
                        Mount {
                            parent: parent.clone(),
                            name: item.ident.to_string(),
                            conditional,
                            test_only,
                        },
                    )
                    .is_some()
                {
                    return Err(format!(
                        "Ungrep source has multiple external module mounts: {child}"
                    ));
                }
            }
        }
        for (file, _) in files {
            bind_module(
                file,
                &mounts,
                &file_flags,
                &mut self.file_modules,
                &mut self.file_flags,
                &mut BTreeSet::new(),
            )?;
        }
        Ok(())
    }

    pub fn build(files: &[(String, syn::File)]) -> Result<Self, String> {
        let mut c = Self::default();
        c.bind_files(files)?;
        for (file, ast) in files {
            let logical = c
                .file_modules
                .get(file)
                .ok_or("Ungrep file binding missing")?
                .clone();
            c.declarations(&logical, file, &ast.items);
        }
        let ambiguous: Vec<_> = c
            .module_origins
            .iter()
            .filter(|(_, files)| files.len() > 1)
            .map(|(m, _)| m.clone())
            .chain(c.collisions.iter().cloned())
            .take(8)
            .collect();
        if !ambiguous.is_empty() {
            return Err(format!(
                "Ungrep ambiguous Rust module/symbol identities: {}; narrow corpus to one crate target rather than merging namespaces",
                ambiguous.join(", ")
            ));
        }
        Ok(c)
    }
    fn symbol(&mut self, key: String, file: &str) {
        if self.symbols.insert(key.clone(), file.into()).is_some() {
            self.collisions.insert(key);
        }
    }
    fn declarations(&mut self, m: &str, file: &str, items: &[syn::Item]) {
        self.module_origins
            .entry(m.into())
            .or_default()
            .insert(file.into());
        let mut aliases = BTreeMap::new();
        let mut names = BTreeSet::new();
        for item in items {
            match item {
                syn::Item::Use(u) => {
                    let mut found = BTreeMap::new();
                    imports(&u.tree, "", &mut found);
                    if found.is_empty() {
                        self.glob_modules.insert(m.into());
                    }
                    for (alias, target) in found {
                        if flags(&u.attrs).0
                            || aliases.get(&alias).is_some_and(|old| old != &target)
                        {
                            self.uncertain_aliases
                                .entry(m.into())
                                .or_default()
                                .insert(alias.clone());
                        }
                        aliases.insert(alias, target);
                    }
                }
                syn::Item::Struct(s) => {
                    names.insert(s.ident.to_string());
                    self.symbol(format!("{m}::{}", s.ident), file);
                }
                syn::Item::Enum(e) => {
                    names.insert(e.ident.to_string());
                    self.symbol(format!("{m}::{}", e.ident), file);
                }
                syn::Item::Fn(f) => {
                    names.insert(f.sig.ident.to_string());
                    self.symbol(format!("{m}::{}", f.sig.ident), file);
                }
                syn::Item::Mod(v) => {
                    names.insert(v.ident.to_string());
                    let (c, t) = flags(&v.attrs);
                    if c {
                        self.conditional_modules.insert(format!("{m}::{}", v.ident));
                    }
                    if t {
                        self.test_modules.insert(format!("{m}::{}", v.ident));
                    }
                }
                _ => (),
            }
        }
        self.aliases.insert(m.into(), aliases);
        self.local_names.insert(m.into(), names);
        for item in items {
            match item {
                syn::Item::Struct(s) => {
                    let fields = s
                        .fields
                        .iter()
                        .filter_map(|f| {
                            Some((
                                f.ident.as_ref()?.to_string(),
                                self.resolve(
                                    m,
                                    &path_text(&match &f.ty {
                                        syn::Type::Path(p) => p.path.clone(),
                                        _ => return None,
                                    }),
                                )?,
                            ))
                        })
                        .collect();
                    self.fields.insert(format!("{m}::{}", s.ident), fields);
                }
                syn::Item::Impl(i) if i.trait_.is_none() => {
                    if let syn::Type::Path(p) = &*i.self_ty
                        && let Some(owner) = self.resolve(m, &path_text(&p.path))
                    {
                        for item in &i.items {
                            if let syn::ImplItem::Fn(f) = item {
                                self.symbol(format!("{owner}::{}", f.sig.ident), file);
                            }
                        }
                    }
                }
                syn::Item::Mod(v) => {
                    if let Some((_, items)) = &v.content {
                        self.declarations(&format!("{m}::{}", v.ident), file, items);
                    }
                }
                _ => (),
            }
        }
    }
    fn resolve(&self, m: &str, path: &str) -> Option<String> {
        let first = path.split("::").next()?;
        if self
            .uncertain_aliases
            .get(m)
            .is_some_and(|a| a.contains(first))
            || self.glob_modules.contains(m) && !matches!(first, "crate" | "self" | "super")
        {
            return None;
        }
        if let Some(alias) = self.aliases.get(m).and_then(|a| a.get(first)) {
            let expanded = format!("{}{}", alias, &path[first.len()..]);
            if expanded.starts_with("crate::")
                || expanded.starts_with("self::")
                || expanded.starts_with("super::")
            {
                return Some(base_path(m, &expanded));
            }
            return Some(expanded);
        }
        if matches!(first, "crate" | "self" | "super") {
            return Some(base_path(m, path));
        }
        if self
            .local_names
            .get(m)
            .is_some_and(|names| names.contains(first))
        {
            return Some(base_path(m, path));
        }
        if matches!(
            first,
            "std" | "serde_json" | "serde_yaml" | "reqwest" | "rusqlite" | "egui"
        ) {
            return Some(path.into());
        }
        let candidate = base_path(m, path);
        self.symbols.contains_key(&candidate).then_some(candidate)
    }
}

pub fn extract(
    file: &str,
    sha: &str,
    source: &str,
    ast: &syn::File,
    catalog: &Catalog,
) -> CachedFile {
    extract_with_functions(file, sha, source, ast, catalog, false).0
}

/// Exact syntax spans belonging to the same function identities as observations.
pub(crate) struct FunctionSpan {
    pub owner: String,
    pub symbol: String,
    pub item: proc_macro2::Span,
    pub signature: proc_macro2::Span,
    pub body: proc_macro2::Span,
    pub private: bool,
    pub conditional: bool,
    pub test_only: bool,
}

pub(crate) fn extract_with_functions(
    file: &str,
    sha: &str,
    source: &str,
    ast: &syn::File,
    catalog: &Catalog,
    collect_functions: bool,
) -> (CachedFile, Vec<FunctionSpan>) {
    let (file_conditional, file_test) = flags(&ast.attrs);
    let name = catalog
        .file_modules
        .get(file)
        .cloned()
        .unwrap_or_else(|| module(file));
    let inherited = catalog.file_flags.get(file).copied().unwrap_or_default();
    let mut collector = Collector {
        file,
        sha,
        source,
        catalog,
        module: name.clone(),
        owner: name.clone(),
        function: String::new(),
        variables: BTreeMap::new(),
        blocked: BTreeSet::new(),
        conditional: file_conditional
            || inherited.0
            || catalog
                .conditional_modules
                .iter()
                .any(|m| name == *m || name.starts_with(&format!("{m}::"))),
        test_only: file_test
            || inherited.1
            || catalog
                .test_modules
                .iter()
                .any(|m| name == *m || name.starts_with(&format!("{m}::"))),
        write: false,
        observations: Vec::new(),
        functions: collect_functions.then(Vec::new),
        gaps: catalog.binding_gaps.get(file).cloned().unwrap_or_default(),
    };
    collector.visit_file(ast);
    lexical::decorate(
        source,
        ast,
        &mut collector.observations,
        &mut collector.gaps,
    );
    let observations_complete = collector.gaps.is_empty()
        && !collector
            .observations
            .iter()
            .any(|o| o.conditional && !o.test_only);
    (
        CachedFile {
            sha256: sha.into(),
            observations: collector.observations,
            gaps: collector.gaps,
            observations_complete,
        },
        collector.functions.unwrap_or_default(),
    )
}
struct Collector<'a> {
    file: &'a str,
    sha: &'a str,
    source: &'a str,
    catalog: &'a Catalog,
    module: String,
    owner: String,
    function: String,
    variables: BTreeMap<String, String>,
    blocked: BTreeSet<String>,
    conditional: bool,
    test_only: bool,
    write: bool,
    observations: Vec<Observation>,
    functions: Option<Vec<FunctionSpan>>,
    gaps: Vec<String>,
}
impl Collector<'_> {
    fn gap(&mut self, detail: String) {
        if !self.test_only {
            self.gaps.push(detail);
        }
    }
    fn emit(
        &mut self,
        span: proc_macro2::Span,
        kind: ObservationKind,
        target: Option<String>,
        basis: &str,
    ) {
        let start = span.start();
        let end = span.end();
        let syntax = self
            .source
            .lines()
            .skip(start.line.saturating_sub(1))
            .take(end.line.saturating_sub(start.line) + 1)
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(512)
            .collect::<String>();
        let id = super::hash(
            format!(
                "{}:{}:{}:{}:{kind:?}:{target:?}",
                self.file, self.sha, start.line, start.column
            )
            .as_bytes(),
        );
        let target_file = target
            .as_ref()
            .and_then(|t| self.catalog.symbols.get(t))
            .cloned();
        self.observations.push(Observation {
            id,
            file: self.file.into(),
            file_sha256: self.sha.into(),
            start_line: start.line,
            end_line: end.line,
            start_column: start.column,
            owner: self.owner.clone(),
            function: self.function.clone(),
            lexical_scope: None,
            kind,
            target,
            target_file,
            syntax,
            resolution: basis.into(),
            conditional: self.conditional,
            test_only: self.test_only,
        });
    }
    fn expr_type(&self, e: &syn::Expr) -> Option<String> {
        match e {
            syn::Expr::Path(p) if p.qself.is_none() => {
                self.variables.get(&path_text(&p.path)).cloned()
            }
            syn::Expr::Field(f) => {
                let owner = self.expr_type(&f.base)?;
                let syn::Member::Named(name) = &f.member else {
                    return None;
                };
                self.catalog
                    .fields
                    .get(&owner)?
                    .get(&name.to_string())
                    .cloned()
            }
            syn::Expr::Reference(r) => self.expr_type(&r.expr),
            syn::Expr::Paren(p) => self.expr_type(&p.expr),
            _ => None,
        }
    }
    fn body(
        &mut self,
        sig: &syn::Signature,
        body: &syn::Block,
        attrs: &[syn::Attribute],
        item: proc_macro2::Span,
        visibility: &syn::Visibility,
    ) {
        let saved = (
            self.function.clone(),
            self.variables.clone(),
            self.blocked.clone(),
            self.conditional,
            self.test_only,
        );
        self.function = format!("{}::{}", self.owner, sig.ident);
        self.variables.clear();
        self.blocked.clear();
        self.variables.insert("self".into(), self.owner.clone());
        for arg in &sig.inputs {
            if let syn::FnArg::Typed(arg) = arg
                && let syn::Pat::Ident(p) = &*arg.pat
            {
                self.blocked.insert(p.ident.to_string());
                let ty = match &*arg.ty {
                    syn::Type::Reference(r) => &*r.elem,
                    t => t,
                };
                if let syn::Type::Path(t) = ty
                    && let Some(t) = self.catalog.resolve(&self.module, &path_text(&t.path))
                {
                    self.variables.insert(p.ident.to_string(), t);
                }
            }
        }
        struct Bindings {
            names: BTreeSet<String>,
            roots: BTreeSet<String>,
            wildcard: bool,
        }
        impl<'ast> Visit<'ast> for Bindings {
            fn visit_pat_ident(&mut self, p: &'ast syn::PatIdent) {
                self.names.insert(p.ident.to_string());
            }
            fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
                let mut aliases = BTreeMap::new();
                imports(&u.tree, "", &mut aliases);
                self.wildcard |= aliases.is_empty();
                self.names.extend(aliases.into_keys());
            }
            fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
                self.names.insert(m.ident.to_string());
            }
            fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
                self.names.insert(f.sig.ident.to_string());
            }
            fn visit_expr_path(&mut self, p: &'ast syn::ExprPath) {
                if let Some(first) = p.path.segments.first() {
                    self.roots.insert(first.ident.to_string());
                }
            }
        }
        let mut bindings = Bindings {
            names: BTreeSet::new(),
            roots: BTreeSet::new(),
            wildcard: false,
        };
        bindings.visit_block(body);
        if bindings.wildcard {
            bindings.names.extend(bindings.roots);
        }
        for name in &bindings.names {
            self.variables.remove(name);
        }
        self.blocked.extend(bindings.names);
        let (conditional, test) = flags(attrs);
        self.conditional |= conditional;
        self.test_only |= test;
        if bindings.wildcard {
            self.gap(format!(
                "{}:{} local wildcard import makes call resolution uncertain",
                self.file,
                sig.span().start().line
            ));
        }
        self.emit(
            sig.span(),
            ObservationKind::FunctionDeclaration,
            Some(self.function.clone()),
            "function signature declaration",
        );
        if let Some(functions) = &mut self.functions {
            functions.push(FunctionSpan {
                owner: self.owner.clone(),
                symbol: self.function.clone(),
                item,
                signature: sig.span(),
                body: body.span(),
                private: matches!(visibility, syn::Visibility::Inherited),
                conditional: self.conditional,
                test_only: self.test_only,
            });
        }
        self.visit_block(body);
        (
            self.function,
            self.variables,
            self.blocked,
            self.conditional,
            self.test_only,
        ) = saved;
    }
    fn call(&mut self, span: proc_macro2::Span, target: Option<String>, basis: &str) {
        let kind = match target.as_deref() {
            Some(
                "std::fs::write"
                | "std::fs::read"
                | "std::fs::read_to_string"
                | "std::fs::remove_file"
                | "std::fs::File::create"
                | "std::fs::File::open",
            ) => ObservationKind::FilesystemAccess,
            Some("serde_json::to_string" | "serde_json::to_vec" | "serde_yaml::to_string") => {
                ObservationKind::Serialize
            }
            Some("serde_json::from_str" | "serde_json::from_slice" | "serde_yaml::from_str") => {
                ObservationKind::Deserialize
            }
            Some("reqwest::blocking::get" | "reqwest::get") => ObservationKind::NetworkAccess,
            Some("rusqlite::Connection::execute" | "rusqlite::Connection::query_row") => {
                ObservationKind::DatabaseAccess
            }
            Some("egui::Ui::button" | "egui::Ui::label") => ObservationKind::UiAction,
            _ => ObservationKind::Call,
        };
        if target.is_none() {
            self.gap(format!(
                "{}:{} unresolved call",
                self.file,
                span.start().line
            ));
        }
        self.emit(span, kind, target, basis);
    }
}
impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_item_mod(&mut self, m: &'ast syn::ItemMod) {
        let saved = (
            self.module.clone(),
            self.owner.clone(),
            self.conditional,
            self.test_only,
        );
        self.module = format!("{}::{}", self.module, m.ident);
        self.owner = self.module.clone();
        let (c, t) = flags(&m.attrs);
        self.conditional |= c;
        self.test_only |= t;
        if let Some((_, items)) = &m.content {
            for item in items {
                self.visit_item(item);
            }
        }
        (self.module, self.owner, self.conditional, self.test_only) = saved;
    }
    fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
        let saved = (self.conditional, self.test_only);
        let (c, t) = flags(&u.attrs);
        self.conditional |= c;
        self.test_only |= t;
        let mut imports_map = BTreeMap::new();
        imports(&u.tree, "", &mut imports_map);
        for target in imports_map.values() {
            self.emit(
                u.span(),
                ObservationKind::ModuleImport,
                self.catalog.resolve(&self.module, target),
                "lexical import declaration",
            );
        }
        if imports_map.is_empty() {
            self.gap(format!(
                "{}:{} wildcard import not resolved",
                self.file,
                u.span().start().line
            ));
        }
        (self.conditional, self.test_only) = saved;
    }
    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        if !self.function.is_empty() {
            self.gap(format!(
                "{}:{} nested function not resolved",
                self.file,
                f.span().start().line
            ));
            return;
        }
        if matches!(f.vis, syn::Visibility::Public(_)) {
            self.emit(
                f.sig.span(),
                ObservationKind::ApiBoundary,
                Some(format!("{}::{}", self.owner, f.sig.ident)),
                "public function declaration",
            );
        }
        self.body(&f.sig, &f.block, &f.attrs, f.span(), &f.vis);
    }
    fn visit_item_impl(&mut self, i: &'ast syn::ItemImpl) {
        if i.trait_.is_some() {
            self.gap(format!(
                "{}:{} trait implementation not resolved",
                self.file,
                i.span().start().line
            ));
            return;
        }
        let owner = match &*i.self_ty {
            syn::Type::Path(p) => self.catalog.resolve(&self.module, &path_text(&p.path)),
            _ => None,
        };
        let Some(owner) = owner else {
            self.gap(format!(
                "{}:{} inherent implementation owner not resolved",
                self.file,
                i.span().start().line
            ));
            return;
        };
        let saved = (self.owner.clone(), self.conditional, self.test_only);
        self.owner = owner;
        let (c, t) = flags(&i.attrs);
        self.conditional |= c;
        self.test_only |= t;
        for item in &i.items {
            if let syn::ImplItem::Fn(f) = item {
                self.body(&f.sig, &f.block, &f.attrs, f.span(), &f.vis);
            }
        }
        (self.owner, self.conditional, self.test_only) = saved;
    }
    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        let target = match &*c.func {
            syn::Expr::Path(p)
                if p.qself.is_none()
                    && !self.blocked.contains(
                        &p.path
                            .segments
                            .first()
                            .map(|s| s.ident.to_string())
                            .unwrap_or_default(),
                    ) =>
            {
                self.catalog.resolve(&self.module, &path_text(&p.path))
            }
            _ => None,
        };
        self.call(c.span(), target, "lexical path; runtime effects unverified");
        visit::visit_expr_call(self, c);
    }
    fn visit_expr_method_call(&mut self, c: &'ast syn::ExprMethodCall) {
        let target = self
            .expr_type(&c.receiver)
            .map(|t| format!("{t}::{}", c.method))
            .filter(|t| self.catalog.symbols.contains_key(t));
        self.call(
            c.span(),
            target,
            "declared receiver type/inherent method; runtime effects unverified",
        );
        visit::visit_expr_method_call(self, c);
    }
    fn visit_expr_assign(&mut self, a: &'ast syn::ExprAssign) {
        let old = self.write;
        self.write = true;
        self.visit_expr(&a.left);
        self.write = false;
        self.visit_expr(&a.right);
        self.write = old;
    }
    fn visit_expr_binary(&mut self, b: &'ast syn::ExprBinary) {
        let assign = matches!(
            b.op,
            syn::BinOp::AddAssign(_)
                | syn::BinOp::SubAssign(_)
                | syn::BinOp::MulAssign(_)
                | syn::BinOp::DivAssign(_)
                | syn::BinOp::RemAssign(_)
                | syn::BinOp::BitXorAssign(_)
                | syn::BinOp::BitAndAssign(_)
                | syn::BinOp::BitOrAssign(_)
                | syn::BinOp::ShlAssign(_)
                | syn::BinOp::ShrAssign(_)
        );
        if assign {
            let old = self.write;
            self.write = true;
            self.visit_expr(&b.left);
            self.write = false;
            self.visit_expr(&b.right);
            self.write = old;
        } else {
            visit::visit_expr_binary(self, b);
        }
    }
    fn visit_expr_field(&mut self, f: &'ast syn::ExprField) {
        if self.expr_type(&f.base).is_none() {
            self.gap(format!(
                "{}:{} field receiver type unresolved",
                self.file,
                f.span().start().line
            ));
        }
        self.emit(
            f.span(),
            if self.write {
                ObservationKind::StateWrite
            } else {
                ObservationKind::StateRead
            },
            self.expr_type(&f.base),
            "field access; owner type when declared",
        );
        if self.write
            && let Some(value_type) = self.expr_type(&syn::Expr::Field(f.clone()))
        {
            self.emit(
                f.span(),
                ObservationKind::StateWrite,
                Some(value_type),
                "replacement of a field with this declared type",
            );
        }
        // One observation for the outer access; nested receivers are not independent writes.
    }
    fn visit_expr_index(&mut self, i: &'ast syn::ExprIndex) {
        let old = self.write;
        self.visit_expr(&i.expr);
        self.write = false;
        self.visit_expr(&i.index);
        self.write = old;
    }
    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        self.gap(format!(
            "{}:{} macro body not expanded",
            self.file,
            m.span().start().line
        ));
    }
    fn visit_expr_return(&mut self, r: &'ast syn::ExprReturn) {
        self.emit(
            r.span(),
            ObservationKind::ExplicitReturn,
            Some(self.function.clone()),
            "explicit return expression; not a control-flow proof of early return preference",
        );
        visit::visit_expr_return(self, r);
    }
}

#[cfg(test)]
#[path = "module_binding_tests.rs"]
mod module_binding_tests;

#[cfg(test)]
#[path = "lexical_tests.rs"]
mod lexical_tests;

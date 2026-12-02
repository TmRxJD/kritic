//! Conservative AST-only local scopes. These facts never create resource ownership.
use super::super::types::{LexicalScope, Observation, ObservationKind};
use proc_macro2::{Span, TokenTree};
use std::collections::{BTreeMap, BTreeSet};
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

type Position = (usize, usize);
const RESOLVED_IMMEDIATE_CLOSURE_CALL: &str = "direct literal immediately-invoked closure expression; syntax proves callee, execution unproven";
const RESOLVED_CLOSURE_CALL: &str = "unique literal closure binding; visible direct call; no syntactic reassignment, escape or alias use";
fn start(span: Span) -> Position {
    let p = span.start();
    (p.line, p.column)
}
fn end(span: Span) -> Position {
    let p = span.end();
    (p.line, p.column)
}
fn matches_span(observation: &Observation, span: Span) -> bool {
    let (end_line, end_column) = end(span);
    (observation.start_line, observation.start_column) == start(span)
        && observation.end_line == end_line
        && observation.end_column == Some(end_column)
}
fn contains(span: Span, at: Position) -> bool {
    start(span) <= at && at <= end(span)
}
fn ident(path: &syn::ExprPath) -> Option<String> {
    (path.qself.is_none()
        && path.path.leading_colon.is_none()
        && path.path.segments.len() == 1
        && matches!(&path.path.segments[0].arguments, syn::PathArguments::None))
    .then(|| path.path.segments[0].ident.to_string())
}
fn symbol(function: &str, kind: &str, name: &str, span: Span) -> String {
    let (line, column) = start(span);
    format!("{function}::{kind}::{name}@{line}:{column}")
}
fn literal_closure(expression: &syn::Expr) -> Option<&syn::ExprClosure> {
    let mut expression = expression;
    loop {
        match expression {
            syn::Expr::Paren(parenthesized) => expression = &parenthesized.expr,
            syn::Expr::Closure(closure) => return Some(closure),
            _ => return None,
        }
    }
}
struct Binding {
    name: String,
    declaration: Span,
    visible: Position,
    block_end: Position,
    closure: Option<Span>,
    conditional: bool,
}
struct Scope {
    span: Span,
    kind: LexicalScope,
}
struct Reference {
    name: String,
    span: Span,
    write: bool,
}
#[derive(Default)]
struct Scan {
    function: String,
    counts: BTreeMap<String, usize>,
    bindings: Vec<Binding>,
    scopes: Vec<Scope>,
    blocks: Vec<Position>,
    nondirect: BTreeSet<String>,
    calls: Vec<(String, Span)>,
    immediate: BTreeMap<Position, String>,
    immediate_calls: Vec<(Span, Span, String)>,
    references: Vec<Reference>,
    wildcard: bool,
}
impl Scan {
    fn scope_at(&self, at: Position) -> Option<&LexicalScope> {
        self.scopes
            .iter()
            .filter(|scope| contains(scope.span, at))
            .max_by_key(|scope| start(scope.span))
            .map(|scope| &scope.kind)
    }
    fn binding_at(&self, name: &str, at: Position) -> Option<usize> {
        if self.counts.get(name) != Some(&1) {
            return None;
        }
        self.bindings.iter().position(|binding| {
            !binding.conditional
                && binding.name == name
                && binding.visible <= at
                && at < binding.block_end
        })
    }
    fn token_names(&mut self, stream: proc_macro2::TokenStream) {
        for token in stream {
            match token {
                TokenTree::Ident(name) => {
                    self.nondirect.insert(name.to_string());
                }
                TokenTree::Group(group) => self.token_names(group.stream()),
                _ => (),
            }
        }
    }
}
impl<'ast> Visit<'ast> for Scan {
    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.blocks.push(end(block.span()));
        visit::visit_block(self, block);
        self.blocks.pop();
    }
    fn visit_pat_ident(&mut self, pattern: &'ast syn::PatIdent) {
        *self.counts.entry(pattern.ident.to_string()).or_default() += 1;
        visit::visit_pat_ident(self, pattern);
    }
    fn visit_local(&mut self, local: &'ast syn::Local) {
        if let syn::Pat::Ident(pattern) = &local.pat {
            let closure = local.init.as_ref().and_then(|init| {
                if let syn::Expr::Closure(closure) = &*init.expr {
                    Some(closure.span())
                } else {
                    None
                }
            });
            self.bindings.push(Binding {
                name: pattern.ident.to_string(),
                declaration: pattern.span(),
                visible: end(local.span()),
                block_end: self.blocks.last().copied().unwrap_or((0, 0)),
                closure,
                conditional: local
                    .attrs
                    .iter()
                    .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr")),
            });
        }
        visit::visit_local(self, local);
    }
    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        let name = self
            .bindings
            .iter()
            .find(|binding| {
                binding
                    .closure
                    .is_some_and(|span| start(span) == start(closure.span()))
            })
            .filter(|binding| !binding.conditional)
            .map(|binding| (&binding.name, binding.declaration));
        let conditional = closure
            .attrs
            .iter()
            .any(|a| a.path().is_ident("cfg") || a.path().is_ident("cfg_attr"));
        let immediate = self.immediate.get(&start(closure.span())).cloned();
        let kind = match (conditional, name, immediate) {
            (false, Some((name, declaration)), _) => LexicalScope::NamedClosure {
                symbol: symbol(&self.function, "closure", name, declaration),
            },
            (false, None, Some(symbol)) => LexicalScope::ImmediateClosure { symbol },
            _ => {
                let (line, column) = start(closure.span());
                LexicalScope::UnsupportedClosure { line, column }
            }
        };
        self.scopes.push(Scope {
            span: closure.span(),
            kind,
        });
        visit::visit_expr_closure(self, closure);
    }
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*call.func
            && let Some(name) = ident(path)
        {
            self.calls.push((name, call.span()));
            for argument in &call.args {
                self.visit_expr(argument);
            }
        } else if let Some(closure) = literal_closure(&call.func) {
            let immediate = symbol(&self.function, "immediate", "literal", closure.span());
            self.immediate
                .insert(start(closure.span()), immediate.clone());
            self.immediate_calls
                .push((call.span(), closure.span(), immediate));
            self.visit_expr(&call.func);
            for argument in &call.args {
                self.visit_expr(argument);
            }
        } else {
            visit::visit_expr_call(self, call);
        }
    }
    fn visit_expr_path(&mut self, path: &'ast syn::ExprPath) {
        if let Some(name) = ident(path) {
            self.nondirect.insert(name.clone());
            self.references.push(Reference {
                name,
                span: path.span(),
                write: false,
            });
        }
        visit::visit_expr_path(self, path);
    }
    fn visit_expr_assign(&mut self, assignment: &'ast syn::ExprAssign) {
        if let syn::Expr::Path(path) = &*assignment.left
            && let Some(name) = ident(path)
        {
            self.nondirect.insert(name.clone());
            self.references.push(Reference {
                name,
                span: path.span(),
                write: true,
            });
            self.visit_expr(&assignment.right);
        } else {
            visit::visit_expr_assign(self, assignment);
        }
    }
    fn visit_expr_binary(&mut self, binary: &'ast syn::ExprBinary) {
        let assign = matches!(
            binary.op,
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
        if assign
            && let syn::Expr::Path(path) = &*binary.left
            && let Some(name) = ident(path)
        {
            self.nondirect.insert(name.clone());
            self.references.push(Reference {
                name: name.clone(),
                span: path.span(),
                write: false,
            });
            self.references.push(Reference {
                name,
                span: path.span(),
                write: true,
            });
            self.visit_expr(&binary.right);
        } else {
            visit::visit_expr_binary(self, binary);
        }
    }
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        struct Names<'a>(&'a mut Scan);
        impl<'ast> Visit<'ast> for Names<'_> {
            fn visit_use_name(&mut self, name: &'ast syn::UseName) {
                *self.0.counts.entry(name.ident.to_string()).or_default() += 1;
            }
            fn visit_use_rename(&mut self, name: &'ast syn::UseRename) {
                *self.0.counts.entry(name.rename.to_string()).or_default() += 1;
            }
            fn visit_use_glob(&mut self, _: &'ast syn::UseGlob) {
                self.0.wildcard = true;
            }
        }
        Names(self).visit_use_tree(&item.tree);
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.token_names(mac.tokens.clone());
    }
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        *self.counts.entry(item.sig.ident.to_string()).or_default() += 1;
    }
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        *self.counts.entry(item.ident.to_string()).or_default() += 1;
    }
}

fn fact(
    template: &Observation,
    source: &str,
    span: Span,
    kind: ObservationKind,
    target: String,
    scope: Option<LexicalScope>,
    resolution: &str,
) -> Observation {
    let mut observation = template.clone();
    let begin = span.start();
    observation.kind = kind;
    observation.start_line = begin.line;
    observation.start_column = begin.column;
    let finish = span.end();
    observation.end_line = finish.line;
    observation.end_column = Some(finish.column);
    observation.target = Some(target);
    observation.target_file = Some(template.file.clone());
    observation.lexical_scope = scope;
    observation.syntax = source
        .lines()
        .skip(begin.line.saturating_sub(1))
        .take(span.end().line.saturating_sub(begin.line) + 1)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(512)
        .collect();
    observation.resolution = resolution.into();
    observation
}

fn function(
    sig: &syn::Signature,
    body: &syn::Block,
    source: &str,
    observations: &mut Vec<Observation>,
    gaps: &mut Vec<String>,
) {
    let Some(template) = observations
        .iter()
        .find(|observation| {
            observation.kind == ObservationKind::FunctionDeclaration
                && (observation.start_line, observation.start_column) == start(sig.span())
        })
        .cloned()
    else {
        return;
    };
    let mut scan = Scan {
        function: template.function.clone(),
        ..Scan::default()
    };
    scan.visit_signature(sig);
    scan.visit_block(body);
    for observation in observations
        .iter_mut()
        .filter(|observation| observation.function == template.function)
    {
        observation.lexical_scope = scan
            .scope_at((observation.start_line, observation.start_column))
            .cloned();
    }
    for scope in &scan.scopes {
        match &scope.kind {
            LexicalScope::NamedClosure { symbol } => observations.push(fact(
                &template,
                source,
                scope.span,
                ObservationKind::NamedClosureDeclaration,
                symbol.clone(),
                Some(scope.kind.clone()),
                "literal let-bound closure; declaration only, invocation unproven",
            )),
            LexicalScope::ImmediateClosure { symbol } => observations.push(fact(
                &template, source, scope.span, ObservationKind::ImmediateClosureDeclaration,
                symbol.clone(), Some(scope.kind.clone()),
                "literal closure expression used directly as a call callee; runtime execution unproven",
            )),
            LexicalScope::UnsupportedClosure { line, .. } if !template.test_only => {
                gaps.push(format!(
                    "{}:{line} anonymous, nonliteral-binding or conditional closure scope unsupported",
                    template.file
                ))
            }
            LexicalScope::UnsupportedClosure { .. } => (),
        }
    }
    for (call_span, closure_span, symbol) in &scan.immediate_calls {
        if !matches!(
            scan.scope_at(start(*closure_span)),
            Some(LexicalScope::ImmediateClosure { .. })
        ) {
            continue;
        }
        if let Some(observation) = observations.iter_mut().find(|observation| {
            observation.function == template.function
                && observation.kind == ObservationKind::Call
                && matches_span(observation, *call_span)
        }) {
            observation.target = Some(symbol.clone());
            observation.target_file = Some(template.file.clone());
            observation.resolution = RESOLVED_IMMEDIATE_CLOSURE_CALL.into();
        }
    }
    for (name, span) in &scan.calls {
        // A literal destination may be known while its anonymous caller remains
        // unsupported. Keep the observation's existing lexical_scope unchanged;
        // the trace still excludes edges from that unknown source region.
        if scan.wildcard || scan.nondirect.contains(name) {
            continue;
        }
        let Some(index) = scan.binding_at(name, start(*span)) else {
            continue;
        };
        let binding = &scan.bindings[index];
        let Some(closure) = binding.closure else {
            continue;
        };
        let Some(LexicalScope::NamedClosure { symbol }) = scan.scope_at(start(closure)) else {
            continue;
        };
        if let Some(observation) = observations.iter_mut().find(|observation| {
            observation.function == template.function
                && observation.kind == ObservationKind::Call
                && matches_span(observation, *span)
        }) {
            observation.target = Some(symbol.clone());
            observation.target_file = Some(template.file.clone());
            observation.resolution = RESOLVED_CLOSURE_CALL.into();
        }
    }
    let mut captured = BTreeSet::new();
    for reference in &scan.references {
        let at = start(reference.span);
        let current_scope = scan.scope_at(at);
        if !matches!(
            current_scope,
            Some(LexicalScope::NamedClosure { .. } | LexicalScope::ImmediateClosure { .. })
        ) {
            continue;
        }
        let Some(index) = scan.binding_at(&reference.name, at) else {
            continue;
        };
        let binding = &scan.bindings[index];
        // A declaration in any lexically outer region can be referenced by this
        // named body. A local declared inside this same body is not a capture.
        if binding.closure.is_none() && scan.scope_at(start(binding.declaration)) != current_scope {
            captured.insert(index);
        }
    }
    for index in &captured {
        let binding = &scan.bindings[*index];
        observations.push(fact(&template, source, binding.declaration,
            ObservationKind::LocalBindingDeclaration,
            symbol(&template.function, "local", &binding.name, binding.declaration),
            scan.scope_at(start(binding.declaration)).cloned(),
            "source local declaration referenced from a named closure; type and ownership unverified"));
    }
    for reference in &scan.references {
        let at = start(reference.span);
        if matches!(
            scan.scope_at(at),
            Some(LexicalScope::UnsupportedClosure { .. })
        ) {
            continue;
        }
        let Some(index) = scan.binding_at(&reference.name, at) else {
            continue;
        };
        if !captured.contains(&index) {
            continue;
        }
        let binding = &scan.bindings[index];
        observations.push(fact(&template, source, reference.span,
            if reference.write { ObservationKind::LocalBindingWrite } else { ObservationKind::LocalBindingRead },
            symbol(&template.function, "local", &binding.name, binding.declaration),
            scan.scope_at(at).cloned(),
            if reference.write { "direct lexical assignment to the referenced local binding; runtime execution unproven" }
            else { "lexical reference to local binding; no inferred alias, borrow or runtime effects" }));
    }
}

/// Add only explicit lexical facts; retain enclosing function/owner for existing inference.
pub(super) fn decorate(
    source: &str,
    ast: &syn::File,
    observations: &mut Vec<Observation>,
    gaps: &mut Vec<String>,
) {
    struct Functions<'a> {
        source: &'a str,
        observations: &'a mut Vec<Observation>,
        gaps: &'a mut Vec<String>,
    }
    impl<'ast> Visit<'ast> for Functions<'_> {
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            function(
                &item.sig,
                &item.block,
                self.source,
                self.observations,
                self.gaps,
            );
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            function(
                &item.sig,
                &item.block,
                self.source,
                self.observations,
                self.gaps,
            );
        }
    }
    Functions {
        source,
        observations,
        gaps,
    }
    .visit_file(ast);
    // Retire only the resolution gap that was actually resolved. A different
    // unresolved call on the same line must keep that source line uncertain.
    let resolved: BTreeSet<_> = observations
        .iter()
        .filter(|o| {
            o.resolution == RESOLVED_CLOSURE_CALL || o.resolution == RESOLVED_IMMEDIATE_CLOSURE_CALL
        })
        .map(|o| format!("{}:{} unresolved call", o.file, o.start_line))
        .collect();
    let unresolved: BTreeSet<_> = observations
        .iter()
        .filter(|o| o.kind == ObservationKind::Call && o.target.is_none())
        .map(|o| format!("{}:{} unresolved call", o.file, o.start_line))
        .collect();
    gaps.retain(|gap| !resolved.contains(gap) || unresolved.contains(gap));
}

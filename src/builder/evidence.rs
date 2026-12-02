use super::{Convention, Request, Review};
use crate::ungrep::{
    ObservationKind,
    extract::{self, Catalog},
};
use proc_macro2::{Span, TokenStream, TokenTree};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

const MAX_FUNCTIONS: usize = 4096;
const MAX_TARGETS: usize = 12;
const MAX_CANDIDATES: usize = 3;
const MAX_GAPS: usize = 12;

struct Function {
    location: Value,
    path: String,
    symbol: String,
    signature: String,
    signature_key: String,
    source: String,
    body_key: String,
    words: BTreeSet<String>,
    calls: BTreeSet<String>,
    effects: BTreeSet<String>,
    uncertain: bool,
    test_only: bool,
    private: bool,
    lines: Range<usize>,
}

fn at(source: &str, span: Span) -> Option<&str> {
    source.get(span.byte_range())
}

fn type_key(signature: &str) -> String {
    use syn::spanned::Spanned;
    let Ok(s) = syn::parse_str::<syn::Signature>(signature) else {
        return String::new();
    };
    let inputs = s
        .inputs
        .iter()
        .map(|p| match p {
            syn::FnArg::Typed(t) => at(signature, t.ty.span()).unwrap_or(""),
            syn::FnArg::Receiver(r) => at(signature, r.span()).unwrap_or(""),
        })
        .collect::<Vec<_>>();
    let output = match &s.output {
        syn::ReturnType::Default => "()",
        syn::ReturnType::Type(_, t) => at(signature, t.span()).unwrap_or(""),
    };
    let gates = (
        s.constness.is_some(),
        s.asyncness.is_some(),
        at(signature, s.safety.span()).filter(|_| !matches!(s.safety, syn::Safety::Default)),
        s.abi.as_ref().and_then(|a| at(signature, a.span())),
        s.variadic.is_some(),
    );
    let generics = if s.generics.params.is_empty() {
        ""
    } else {
        at(signature, s.generics.span()).unwrap_or("")
    };
    let where_clause = s
        .generics
        .where_clause
        .as_ref()
        .and_then(|p| at(signature, p.span()))
        .unwrap_or("");
    format!(
        "{gates:?} {} {generics} {where_clause}",
        token_key(&format!("({}) -> {output}", inputs.join(",")))
    )
}

fn token_key(source: &str) -> String {
    source
        .parse::<TokenStream>()
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn words(source: &str) -> BTreeSet<String> {
    const COMMON: &[&str] = &[
        "fn", "mut", "self", "let", "pub", "return", "some", "none", "true", "false", "result",
        "option",
    ];
    source
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 3)
        .map(str::to_lowercase)
        .filter(|s| !COMMON.contains(&s.as_str()))
        .collect()
}

fn traits(source: &str, out: &mut BTreeSet<String>) {
    fn walk(tokens: TokenStream, out: &mut BTreeSet<String>) {
        for token in tokens {
            match token {
                TokenTree::Group(group) => walk(group.stream(), out),
                TokenTree::Punct(p) if p.as_char() == '?' => {
                    out.insert("try_propagation".into());
                }
                TokenTree::Ident(i)
                    if matches!(
                        i.to_string().as_str(),
                        "await" | "unsafe" | "panic" | "unwrap" | "expect"
                    ) =>
                {
                    out.insert(i.to_string());
                }
                _ => (),
            }
        }
    }
    if let Ok(tokens) = source.parse() {
        walk(tokens, out);
    }
}

fn location(
    path: &str,
    sha: &str,
    owner: &str,
    symbol: &str,
    span: Span,
    origin: usize,
    bom_column: usize,
) -> Value {
    let first = span.start();
    let end = span.end();
    let bytes = span.byte_range();
    json!({"path":path,"sha256":sha,"owner":owner,"symbol":symbol,
        "first_line":first.line,"first_column":first.column + if first.line == 1 { bom_column } else { 0 },"end_line":end.line,
        "end_column":end.column + if end.line == 1 { bom_column } else { 0 },"start_byte":bytes.start + origin,"end_byte":bytes.end + origin})
}

fn bounded(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub(super) fn review(
    request: &Request,
    inventory: &crate::commit_policy::BuilderSources,
    convention: Option<&Convention>,
) -> Result<(Value, Option<Value>), String> {
    let mut asts = Vec::new();
    let mut inventory_gaps = inventory.gaps.clone();
    let mut resolution_gaps = Vec::new();
    for (path, text) in &inventory.files {
        match syn::parse_file(text) {
            Ok(ast) => asts.push((path.clone(), ast)),
            Err(e) => inventory_gaps.push(format!("{path}: Rust parse: {e}")),
        }
    }
    if asts.is_empty() {
        inventory_gaps.push("no tracked Rust source parsed in the declared corpus".into());
    }
    let catalog = Catalog::build(&asts)?;
    let mut functions = Vec::new();
    let mut callers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for ((path, ast), text) in asts.iter().filter_map(|pair| {
        inventory
            .files
            .iter()
            .find(|(path, _)| *path == pair.0)
            .map(|(_, text)| (pair, text))
    }) {
        let sha = crate::ungrep::hash(text.as_bytes());
        // Syn strips the BOM and shebang before tokenization. The locator
        // still refers to the original file, including those bytes.
        let bom = usize::from(text.starts_with('\u{feff}'));
        let origin = bom * '\u{feff}'.len_utf8() + ast.shebang.as_ref().map_or(0, String::len);
        let parsed = &text[origin..];
        let (observed, spans) =
            extract::extract_with_functions(path, &sha, parsed, ast, &catalog, true);
        resolution_gaps.extend(observed.gaps.iter().cloned());
        let mut by_function = BTreeMap::<&str, Vec<_>>::new();
        for obs in &observed.observations {
            by_function.entry(&obs.function).or_default().push(obs);
            if obs.kind == ObservationKind::Call
                && let Some(target) = &obs.target
                && !obs.function.is_empty()
                && &obs.function != target
                && !obs.conditional
                && !obs.test_only
            {
                callers
                    .entry(target.clone())
                    .or_default()
                    .insert(obs.function.clone());
            }
        }
        for span in spans {
            if functions.len() >= MAX_FUNCTIONS {
                inventory_gaps.push(format!("builder function count exceeds {MAX_FUNCTIONS}"));
                break;
            }
            let (Some(source), Some(signature), Some(body)) = (
                at(parsed, span.item),
                at(parsed, span.signature),
                at(parsed, span.body),
            ) else {
                inventory_gaps.push(format!(
                    "{path}: unavailable exact source span for {}",
                    span.symbol
                ));
                continue;
            };
            let observations = by_function
                .get(span.symbol.as_str())
                .map_or(&[][..], Vec::as_slice);
            let mut calls = BTreeSet::new();
            let mut effects = BTreeSet::new();
            let mut uncertain = span.conditional;
            for o in observations {
                if o.start_line < span.body.start().line || o.start_line > span.body.end().line {
                    continue;
                }
                match o.kind {
                    ObservationKind::Call
                    | ObservationKind::FilesystemAccess
                    | ObservationKind::NetworkAccess
                    | ObservationKind::DatabaseAccess
                    | ObservationKind::Serialize
                    | ObservationKind::Deserialize
                    | ObservationKind::UiAction => {
                        if let Some(target) = &o.target {
                            calls.insert(target.clone());
                        } else {
                            uncertain = true;
                        }
                    }
                    _ => (),
                }
                if matches!(
                    o.kind,
                    ObservationKind::StateWrite
                        | ObservationKind::FilesystemAccess
                        | ObservationKind::NetworkAccess
                        | ObservationKind::DatabaseAccess
                        | ObservationKind::UiAction
                ) {
                    effects.insert(format!("{:?}", o.kind));
                }
            }
            uncertain |= observed.gaps.iter().any(|gap| {
                gap.strip_prefix(path)
                    .and_then(|s| s.strip_prefix(':'))
                    .and_then(|s| s.split_once(' '))
                    .and_then(|(line, _)| line.parse::<usize>().ok())
                    .is_some_and(|line| {
                        (span.item.start().line..=span.item.end().line).contains(&line)
                    })
            });
            traits(body, &mut effects);
            functions.push(Function {
                location: location(
                    path,
                    &sha,
                    &span.owner,
                    &span.symbol,
                    span.item,
                    origin,
                    bom,
                ),
                path: path.clone(),
                words: words(&format!("{} {signature} {body}", span.symbol)),
                signature_key: type_key(signature),
                symbol: span.symbol,
                signature: signature.into(),
                source: source.into(),
                body_key: token_key(body),
                calls,
                effects,
                uncertain,
                test_only: span.test_only,
                private: span.private,
                lines: span.item.start().line..span.item.end().line.saturating_add(1),
            });
        }
    }
    let selection = inventory
        .staged_edits
        .iter()
        .filter(|(_, ranges)| !ranges.is_empty())
        .count();
    let mut changed = Vec::new();
    let mut unseen_hunks = Vec::new();
    for (path, ranges) in &inventory.staged_edits {
        for hunk in ranges {
            if !functions
                .iter()
                .any(|f| &f.path == path && hunk.affects(&f.lines))
            {
                unseen_hunks.push(format!(
                    "{path}:{} staged hunk has no supported current function",
                    hunk.line()
                ));
            }
        }
    }
    for f in &functions {
        if inventory
            .staged_edits
            .get(&f.path)
            .is_some_and(|hunks| hunks.iter().any(|hunk| hunk.affects(&f.lines)))
        {
            changed.push(f);
        }
    }
    let target_count = if request.staged() { changed.len() } else { 1 };
    let inventory_complete = inventory_gaps.is_empty();
    let coverage_complete = inventory_complete
        && unseen_hunks.is_empty()
        && resolution_gaps.is_empty()
        && target_count <= MAX_TARGETS;
    let can_suggest_niche = inventory_complete
        && resolution_gaps
            .iter()
            .all(|gap| gap.ends_with(" unresolved call"));
    let mut findings = Vec::new();
    let mut model_packet = None;
    if let Review::BeforeEdit { contract } = &request.review {
        let key = type_key(&contract.signature);
        let lookup = words(&format!(
            "{} {} {}",
            contract.signature, contract.purpose, contract.inputs
        ));
        let ranking = rank(&functions, &lookup, &key, None);
        let (finding, packet) = finding(
            request,
            None,
            &ranking,
            can_suggest_niche,
            convention,
            &callers,
        );
        findings.push(finding);
        model_packet = packet;
    } else {
        for f in changed.into_iter().take(MAX_TARGETS) {
            let ranking = rank(&functions, &f.words, &f.signature_key, Some(f));
            let (finding, packet) = finding(
                request,
                Some(f),
                &ranking,
                can_suggest_niche,
                convention,
                &callers,
            );
            findings.push(finding);
            if model_packet.is_none() && target_count == 1 {
                model_packet = packet;
            }
        }
    }
    let count = inventory_gaps.len() + resolution_gaps.len() + unseen_hunks.len();
    let gaps: Vec<_> = inventory_gaps
        .iter()
        .chain(&unseen_hunks)
        .chain(&resolution_gaps)
        .take(MAX_GAPS)
        .map(|v| bounded(v, 512))
        .collect();
    let report = json!({
        "tool":"builder_critic","version":1,"corpus":request.corpus,
        "goal":request.goal,"repository_convention":convention,
        "coverage":{
            "inventory_complete":inventory_complete,"complete":coverage_complete,
            "files_analyzed":asts.len(),"excluded_paths":inventory.excluded,"functions":functions.len(),
            "staged_files_with_hunks":selection,"target_count":target_count,
            "targets_reported":findings.len(),"gap_count":count,"gap_sample":gaps
        },
        "findings":findings,
        "equivalence":"unverified",
        "check_before_consolidation":[
            "Supported inputs, types, units, defaults and boundary values",
            "Outputs, errors, retries and failure after partial work",
            "State ownership, ordering, side effects and concurrency",
            "Caller compatibility and regression checks for representative cases"
        ]
    });
    Ok((report, model_packet))
}

struct Match<'a> {
    function: &'a Function,
    score: usize,
    signals: Vec<&'static str>,
    counterevidence: Vec<&'static str>,
}

fn rank<'a>(
    functions: &'a [Function],
    words: &BTreeSet<String>,
    key: &str,
    subject: Option<&Function>,
) -> Vec<Match<'a>> {
    let mut ranked = Vec::new();
    for candidate in functions {
        if subject.is_some_and(|s| std::ptr::eq(s, candidate))
            || candidate.test_only && subject.is_none_or(|s| !s.test_only)
        {
            continue;
        }
        let same_types = !key.is_empty() && key == candidate.signature_key;
        let same_body =
            subject.is_some_and(|s| !s.body_key.is_empty() && s.body_key == candidate.body_key);
        let same_calls =
            subject.is_some_and(|s| s.calls.intersection(&candidate.calls).next().is_some());
        let overlap = words.intersection(&candidate.words).count();
        let lexical = overlap >= 2 && overlap * 4 >= words.len().min(candidate.words.len());
        if !same_types && !same_body && !same_calls && !lexical {
            continue;
        }
        let mut signals = Vec::new();
        let mut counterevidence = Vec::new();
        if same_types {
            signals.push("same_signature_types");
        } else {
            counterevidence.push("signature_types_or_call_shape_differ");
        }
        if same_body {
            signals.push("same_body_tokens");
        } else if subject.is_some() {
            counterevidence.push("body_tokens_differ");
        }
        if same_calls {
            signals.push("shared_resolved_call");
        }
        if lexical {
            signals.push("overlapping_terms");
        }
        if subject.is_some_and(|s| s.effects != candidate.effects) {
            counterevidence.push("observed_effect_or_failure_syntax_differs");
        }
        if candidate.uncertain || subject.is_some_and(|s| s.uncertain) {
            counterevidence.push("unresolved_or_conditional_behavior");
        }
        if candidate.private {
            counterevidence.push("candidate_has_private_visibility");
        }
        ranked.push(Match {
            function: candidate,
            score: usize::from(same_body) * 24
                + usize::from(same_calls) * 8
                + usize::from(same_types) * 5
                + overlap.min(6),
            signals,
            counterevidence,
        });
    }
    ranked.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.function.path.cmp(&b.function.path))
            .then_with(|| a.function.lines.start.cmp(&b.function.lines.start))
    });
    ranked.truncate(MAX_CANDIDATES);
    ranked
}

fn finding(
    request: &Request,
    subject: Option<&Function>,
    ranking: &[Match<'_>],
    complete: bool,
    convention: Option<&Convention>,
    callers: &BTreeMap<String, BTreeSet<String>>,
) -> (Value, Option<Value>) {
    let contract = match &request.review {
        Review::BeforeEdit { contract } => Some(contract.as_ref()),
        _ => None,
    };
    let targeted_source = subject.map(|f| &f.location);
    let mut disposition = "insufficient_evidence";
    let mut next = "Expand the scoped evidence or inspect the unresolved behavior before deciding.";
    // A shortlist miss does not establish niche behavior. A qualified
    // distinction needs concrete differences from at least one comparison.
    let distinct_comparison = complete
        && !ranking.is_empty()
        && ranking.iter().all(|m| {
            m.counterevidence
                .contains(&"signature_types_or_call_shape_differ")
                && m.counterevidence
                    .contains(&"observed_effect_or_failure_syntax_differs")
                && !m
                    .counterevidence
                    .contains(&"unresolved_or_conditional_behavior")
                && !m.signals.contains(&"shared_resolved_call")
        });
    if distinct_comparison {
        disposition = "niche_candidate";
        next = "The compared alternatives differ in both call shape and observed effects. Confirm the caller's distinct requirement before keeping a separate implementation.";
    } else if let Some(best) = ranking.first() {
        disposition = "reuse_candidate";
        next = if best.signals.contains(&"same_body_tokens") {
            "Check whether callers can use the existing function or share its implementation behind their current wrappers."
        } else {
            "Compare the candidate API and counterevidence; consider a shared implementation only for behavior callers actually share."
        };
    } else if complete && contract.is_some_and(|c| c.variants.len() >= 2) {
        disposition = "builder_candidate";
        next = "Check the supplied construction cases for common defaults and invariants and keep their differing behavior explicit.";
    }
    let candidates = ranking.iter().map(|m| {
        let f = m.function;
        json!({"source":f.location,"signature":bounded(&f.signature,512),
            "signals":m.signals,"counterevidence":m.counterevidence,
            "observed_effect_syntax":f.effects,"shared_calls":subject.map(|s| s.calls.intersection(&f.calls).take(4).collect::<Vec<_>>()).unwrap_or_default(),
            "resolved_caller_count":callers.get(&f.symbol).map_or(0, BTreeSet::len)})
    }).collect::<Vec<_>>();
    let evidence = json!({
        "target":targeted_source,"target_signature":subject.map(|f| bounded(&f.signature,512)),
        "proposed_contract":contract,"disposition":disposition,"next":next,"candidates":candidates,
        "builder_format":convention.map(|c| c.format.as_str()).unwrap_or("Follow an existing repo constructor when the evidence identifies one. Document purpose, signature, inputs, defaults, output, errors, effects and a call example.")
    });
    let packet = if request.use_local_model
        && complete
        && ranking.len() <= 2
        && !ranking.is_empty()
        && ranking.iter().all(|m| m.function.source.len() <= 1200)
        && subject.is_none_or(|f| f.source.len() <= 1200)
    {
        Some(json!({
            "goal":request.goal,"contract":contract,
            "subject":subject.map(function_packet),
            "candidates":ranking.iter().map(|m| function_packet(m.function)).collect::<Vec<_>>()
        }))
    } else {
        None
    };
    (evidence, packet)
}

fn function_packet(f: &Function) -> Value {
    json!({"symbol":f.symbol,"source":f.source,"observed_calls":f.calls,
        "observed_effects":f.effects,"unresolved_in_source_analysis":f.uncertain})
}

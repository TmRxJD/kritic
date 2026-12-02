//! Shared exact lexical identity; static syntax is not runtime causality.
use super::{Compartment, CompartmentKind, LexicalScope, Model, Observation, ObservationKind};
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Symbol {
    pub(crate) name: String,
    pub(crate) file: String,
}

pub(crate) fn relation_kind(kind: ObservationKind) -> Option<&'static str> {
    match kind {
        ObservationKind::Call
        | ObservationKind::Serialize
        | ObservationKind::Deserialize
        | ObservationKind::FilesystemAccess
        | ObservationKind::DatabaseAccess
        | ObservationKind::NetworkAccess
        | ObservationKind::UiAction => Some("syntactic_call"),
        ObservationKind::LocalBindingRead => Some("syntactic_local_reference"),
        ObservationKind::LocalBindingWrite => Some("syntactic_local_assignment"),
        ObservationKind::StateRead => Some("syntactic_state_read"),
        ObservationKind::StateWrite => Some("syntactic_state_write"),
        ObservationKind::ModuleImport => Some("syntactic_import"),
        _ => None,
    }
}
pub(crate) fn source(observation: &Observation) -> Option<Symbol> {
    match &observation.lexical_scope {
        Some(LexicalScope::NamedClosure { symbol } | LexicalScope::ImmediateClosure { symbol }) => {
            return Some(Symbol {
                name: symbol.clone(),
                file: observation.file.clone(),
            });
        }
        Some(LexicalScope::UnsupportedClosure { .. }) => return None,
        None => (),
    }
    let name =
        if observation.kind == ObservationKind::ModuleImport && observation.function.is_empty() {
            &observation.owner
        } else {
            &observation.function
        };
    (!name.is_empty()).then(|| Symbol {
        name: name.clone(),
        file: observation.file.clone(),
    })
}
pub(crate) fn target(observation: &Observation) -> Option<Symbol> {
    if matches!(
        &observation.lexical_scope,
        Some(LexicalScope::UnsupportedClosure { .. })
    ) {
        return None;
    }
    Some(Symbol {
        name: observation.target.clone()?,
        file: observation.target_file.clone()?,
    })
}
pub(crate) fn membership<'a>(
    model: &'a Model,
    file: &str,
) -> Result<Option<&'a Compartment>, String> {
    let mut compartments = model.report.compartments.iter().filter(|compartment| {
        compartment.kind == CompartmentKind::Architecture
            && compartment.members.iter().any(|member| member == file)
    });
    let selected = compartments.next();
    if compartments.next().is_some() {
        return Err(format!(
            "Trace has ambiguous architecture compartment membership: {file}"
        ));
    }
    Ok(selected)
}

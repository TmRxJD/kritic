use cognitive_core::{
    CognitivePurpose, CognitiveRequest, CognitiveResponse, Error, Id, Origin, Provenance,
};
use std::collections::{BTreeMap, BTreeSet};

fn request() -> CognitiveRequest {
    CognitiveRequest {
        purpose: CognitivePurpose::Route,
        context: "Choose a supplied destination".into(),
        choices: BTreeMap::from([(Id::new("route-a").unwrap(), "Existing destination".into())]),
    }
}

#[test]
fn identifiers_preserve_the_complete_allowed_alphabet_and_length_boundary() {
    let alphabet = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-";
    for text in [alphabet.to_string(), "x".repeat(128)] {
        let id = Id::new(text.clone()).unwrap();
        assert_eq!(id.as_str(), text);
        assert_eq!(id.to_string(), text);
        let encoded = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<Id>(&encoded).unwrap(), id);
        assert_eq!(String::from(id), text);
    }
    for invalid in ["x".repeat(129), "has space".into(), "line\nbreak".into()] {
        assert!(matches!(Id::new(invalid), Err(Error::Invalid(_))));
    }
    assert!(serde_json::from_str::<Id>("42").is_err());
}

#[test]
fn candidate_requests_require_a_nonempty_set_of_nonblank_descriptions() {
    let mut request = request();
    assert!(request.validate().is_ok());
    request.choices.clear();
    assert!(matches!(request.validate(), Err(Error::Invalid(_))));
    for blank in ["", " \t\n", "\u{2003}"] {
        request
            .choices
            .insert(Id::new("route-a").unwrap(), blank.into());
        assert!(matches!(request.validate(), Err(Error::Invalid(_))));
    }
    request.choices.insert(
        Id::new("route-a").unwrap(),
        "  Existing destination  ".into(),
    );
    assert!(request.validate().is_ok());
}

#[test]
fn responses_accept_only_supplied_candidates_at_finite_unit_confidence() {
    let request = request();
    for confidence in [0.0, 0.5, 1.0] {
        let response = CognitiveResponse {
            choice: Id::new("route-a").unwrap(),
            confidence,
        };
        assert!(response.validate(&request).is_ok());
        let encoded = serde_json::to_string(&response).unwrap();
        assert_eq!(
            serde_json::from_str::<CognitiveResponse>(&encoded).unwrap(),
            response
        );
    }
    let response = CognitiveResponse {
        choice: Id::new("route-b").unwrap(),
        confidence: 0.5,
    };
    assert!(matches!(
        response.validate(&request),
        Err(Error::EngineProtocol(_))
    ));
}

#[test]
fn responses_reject_nan_infinities_and_out_of_range_confidence() {
    let request = request();
    for confidence in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -f64::EPSILON,
        1.0 + f64::EPSILON,
    ] {
        let response = CognitiveResponse {
            choice: Id::new("route-a").unwrap(),
            confidence,
        };
        assert!(matches!(
            response.validate(&request),
            Err(Error::EngineProtocol(_))
        ));
    }
}

#[test]
fn deserialized_repository_provenance_still_requires_explicit_validation() {
    let invalid: Provenance = serde_json::from_str(
        r#"{"origin":{"Repo":{"repository":"repo","revision":" "}},"sequence":7,"parents":["parent"]}"#,
    )
    .unwrap();
    assert!(matches!(invalid.validate(), Err(Error::Invalid(_))));
    for origin in [
        Origin::User {
            id: Id::new("user").unwrap(),
        },
        Origin::Agent {
            id: Id::new("agent").unwrap(),
        },
        Origin::Engine {
            id: Id::new("engine").unwrap(),
        },
        Origin::Repo {
            repository: "repo".into(),
            revision: "revision".into(),
        },
    ] {
        let value = Provenance {
            origin,
            sequence: u64::MAX,
            parents: BTreeSet::from([Id::new("parent").unwrap()]),
        };
        assert!(value.validate().is_ok());
        assert_eq!(
            serde_json::from_str::<Provenance>(&serde_json::to_string(&value).unwrap()).unwrap(),
            value
        );
    }
}

#[test]
fn candidate_map_serialization_cannot_bypass_identifier_checks() {
    let invalid = r#"{"purpose":"route","context":"","choices":{"../escape":"destination"}}"#;
    assert!(serde_json::from_str::<CognitiveRequest>(invalid).is_err());
    let request = request();
    let decoded: CognitiveRequest =
        serde_json::from_str(&serde_json::to_string(&request).unwrap()).unwrap();
    assert!(decoded.validate().is_ok());
    assert_eq!(decoded.choices, request.choices);
    assert_eq!(decoded.purpose, CognitivePurpose::Route);
}

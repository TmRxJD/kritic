use super::*;

#[test]
fn completion_wait_repetitions_do_not_trigger_repeated_work_advice() {
    let findings = recommendations(&json!({"sessions":[{"session_id":"s","repeated_inputs":80,
        "repeated_completion_waits":80,"repeated_work_candidates":0}]}));
    assert!(!findings.iter().any(|f| f["kind"] == "repeated_inputs"));
}

#[test]
fn deferred_contract_requires_an_explicit_project() {
    assert_eq!(schema()["input_schema"]["required"], json!(["base_dir"]));
}

#[test]
fn recurring_advice_does_not_repeat_the_same_action_for_each_session() {
    let report = json!({"sessions":[{"session_id":"a","single_wrappers":10,"wrappers":10},
        {"session_id":"b","single_wrappers":20,"wrappers":20}]});
    let findings = recommendations(&report);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["session_id"], "b");
}

#[test]
fn findings_are_ranked_bounded_and_never_claim_verified_savings() {
    let snapshot = json!({"sessions":[{"source":"codex","session_id":"s","calls":10,"input_tokens":1_000_000,"uncached_input_tokens":20_000,"output_tokens":30_000,"wrappers":20,"single_wrappers":20,"repeated_inputs":8,"large_outputs":7,"polls":12,"tool_calls":25}]});
    let findings = recommendations(&snapshot);
    assert_eq!(findings.len(), 3);
    for finding in findings {
        assert!(finding["automatically_applied"] == false);
        let scenario = &finding["savings_reference"];
        assert_eq!(scenario["uncached_input_tokens"], 2000);
        assert_eq!(scenario["output_tokens"], 3000);
        assert_eq!(scenario["not_measured_savings"], true);
        assert!(scenario["subscription_percentage"].is_null());
    }
}

#[test]
fn missing_usage_does_not_turn_tools_into_token_estimates() {
    let findings = recommendations(
        &json!({"sessions":[{"session_id":"no_usage","single_wrappers":8,"wrappers":8}]}),
    );
    assert_eq!(findings.len(), 1);
    assert!(findings[0]["savings_reference"].is_null());
}

#[test]
fn large_output_evidence_names_the_collector_threshold() {
    let findings = recommendations(&json!({"sessions":[{"large_outputs":3}]}));
    assert_eq!(
        findings[0]["evidence"]["outputs_at_least_20000_characters"],
        3
    );
}

#[test]
fn changing_windows_are_descriptive_not_causal_savings() {
    let old = json!({"generated_at":"old","telemetry":{"totals":{"output_tokens":500}}});
    let now = json!({"totals":{"output_tokens":100}});
    let compared = comparison(Some(&old), &now);
    assert_eq!(compared["changes"]["output_tokens"]["previous"], 500);
    assert_eq!(compared["changes"]["output_tokens"]["current"], 100);
    assert_eq!(compared["causal_claim"], false);
    assert!(compared["verified_savings"].is_null());
}

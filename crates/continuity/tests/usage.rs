use kritic_continuity::{CaptureFormat, usage::measure};
use serde_json::json;

#[test]
fn native_round_trips_survive_context_compaction_without_reasoning_double_count() {
    let mut rows = vec![
        json!({"type":"token_usage_record","payload":{"response_id":"r1","usage":{"input_tokens":243000,"output_tokens":1000,"reasoning_output_tokens":900}}}),
    ];
    rows.push(rows[0].clone());
    rows.push(json!({"type":"response_item","payload":{"type":"compaction"}}));
    rows.push(json!({"type":"token_usage_record","payload":{"response_id":"r2","usage":{"input_tokens":1000,"output_tokens":20}}}));
    rows.push(json!({"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"output_tokens":999999}}}}));
    let text = rows.iter().map(|r| format!("{r}\n")).collect::<String>();
    let usage = measure(CaptureFormat::CodexJsonl, text.as_bytes()).unwrap();
    assert_eq!(usage.model_responses, Some(2));
    assert_eq!(usage.mean_context_tokens, Some(122000));
    assert_eq!(usage.output_tokens, Some(1020));
}

#[test]
fn absent_usage_is_unknown_not_zero() {
    let usage = measure(CaptureFormat::HermesExport, b"{}").unwrap();
    assert_eq!(usage.model_responses, None);
    assert_eq!(usage.output_tokens, None);
}

#[test]
fn thousands_of_responses_are_distinct_from_current_context_length() {
    let rows = (0..4491).map(|id| format!("{}\n", json!({"type":"token_usage_record",
        "payload":{"response_id":format!("r{id}"),"usage":{"input_tokens":1000,"output_tokens":10}}}))).collect::<String>();
    let usage = measure(CaptureFormat::CodexJsonl, rows.as_bytes()).unwrap();
    assert_eq!(usage.model_responses, Some(4491));
    assert_eq!(usage.mean_context_tokens, Some(1000));
    assert_eq!(usage.output_tokens, Some(44910));
}

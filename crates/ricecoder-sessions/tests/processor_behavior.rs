//! Stream event processing, tool lifecycle, retries and doom-loop detection.

use std::time::Duration;

use ricecoder_sessions::processor::ToolState;
use ricecoder_sessions::{FinishReason, ProcessResult, SessionProcessor, StreamEvent};
use serde_json::json;
use tokio_util::sync::CancellationToken;

fn processor() -> SessionProcessor {
    SessionProcessor::new("s1".into(), "m1".into(), CancellationToken::new())
}

async fn call(p: &mut SessionProcessor, id: &str, input: &str) -> ProcessResult {
    p.process_event(StreamEvent::ToolCallStart {
        id: id.into(),
        name: "tool".into(),
    })
    .await;
    p.process_event(StreamEvent::ToolCallInput {
        id: id.into(),
        input: input.into(),
    })
    .await
}

#[tokio::test]
async fn passive_events_continue_the_stream() {
    let mut p = processor();
    for ev in [
        StreamEvent::Start,
        StreamEvent::TextDelta { text: "hi".into() },
        StreamEvent::ReasoningStart,
        StreamEvent::ReasoningDelta { text: "hm".into() },
        StreamEvent::ReasoningEnd,
    ] {
        assert!(matches!(p.process_event(ev).await, ProcessResult::Continue));
    }
}

#[tokio::test]
async fn finish_and_error_events_map_to_results() {
    let mut p = processor();
    assert!(matches!(
        p.process_event(StreamEvent::Finish {
            reason: FinishReason::Length
        })
        .await,
        ProcessResult::Finished {
            reason: FinishReason::Length
        }
    ));
    assert!(matches!(
        p.process_event(StreamEvent::Error { error: "boom".into() }).await,
        ProcessResult::Error { error } if error == "boom"
    ));
}

#[tokio::test]
async fn cancelled_processors_stop_processing() {
    let cancel = CancellationToken::new();
    let mut p = SessionProcessor::new("s".into(), "m".into(), cancel.clone());
    assert!(!p.is_cancelled());
    cancel.cancel();
    assert!(p.is_cancelled());
    assert!(matches!(
        p.process_event(StreamEvent::Start).await,
        ProcessResult::Cancelled
    ));
}

#[tokio::test]
async fn tool_call_goes_pending_running_completed() {
    let mut p = processor();
    p.process_event(StreamEvent::ToolCallStart {
        id: "t1".into(),
        name: "grep".into(),
    })
    .await;
    assert!(matches!(
        p.tool_state("t1"),
        Some(ToolState::Pending { .. })
    ));

    let r = p
        .process_event(StreamEvent::ToolCallInput {
            id: "t1".into(),
            input: r#"{"q":"x"}"#.into(),
        })
        .await;
    match r {
        ProcessResult::ToolCallRequired { id, input, .. } => {
            assert_eq!(id, "t1");
            assert_eq!(input, json!({"q": "x"}));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        p.tool_state("t1"),
        Some(ToolState::Running { .. })
    ));

    assert!(matches!(
        p.process_event(StreamEvent::ToolResult {
            id: "t1".into(),
            output: "found".into()
        })
        .await,
        ProcessResult::Continue
    ));
    match p.tool_state("t1") {
        Some(ToolState::Completed { input, output, .. }) => {
            assert_eq!(output, "found");
            assert_eq!(input, &json!({"q": "x"}));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(p.tool_states().len(), 1);
}

#[tokio::test]
async fn tool_errors_are_recorded_with_the_input() {
    let mut p = processor();
    call(&mut p, "t", r#"{"a":1}"#).await;
    p.process_event(StreamEvent::ToolError {
        id: "t".into(),
        error: "denied".into(),
    })
    .await;
    match p.tool_state("t") {
        Some(ToolState::Error { input, error, .. }) => {
            assert_eq!(error, "denied");
            assert_eq!(input, &json!({"a": 1}));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn results_for_tools_not_running_are_errors_and_unknown_ids_are_ignored() {
    let mut p = processor();
    p.process_event(StreamEvent::ToolCallStart {
        id: "t".into(),
        name: "n".into(),
    })
    .await;
    for ev in [
        StreamEvent::ToolResult {
            id: "t".into(),
            output: "x".into(),
        },
        StreamEvent::ToolError {
            id: "t".into(),
            error: "x".into(),
        },
    ] {
        assert!(matches!(
            p.process_event(ev).await,
            ProcessResult::Error { error } if error.contains("not in running state")
        ));
    }
    assert!(matches!(
        p.process_event(StreamEvent::ToolResult {
            id: "ghost".into(),
            output: "x".into()
        })
        .await,
        ProcessResult::Continue
    ));
    assert!(p.tool_state("ghost").is_none());
}

#[tokio::test]
async fn tool_input_must_be_json_and_follow_a_start() {
    let mut p = processor();
    assert!(matches!(
        p.process_event(StreamEvent::ToolCallInput {
            id: "never-started".into(),
            input: "{}".into()
        })
        .await,
        ProcessResult::Error { error } if error.contains("not initialized")
    ));
    p.process_event(StreamEvent::ToolCallStart {
        id: "t".into(),
        name: "n".into(),
    })
    .await;
    assert!(matches!(
        p.process_event(StreamEvent::ToolCallInput {
            id: "t".into(),
            input: "{oops".into()
        })
        .await,
        ProcessResult::Error { error } if error.contains("Failed to parse tool input")
    ));
}

#[tokio::test]
async fn three_identical_calls_in_a_row_trip_the_doom_loop_guard() {
    let mut p = processor();
    for i in 0..3 {
        let r = call(&mut p, &format!("t{i}"), r#"{"same":true}"#).await;
        assert!(
            matches!(r, ProcessResult::ToolCallRequired { .. }),
            "call {i}"
        );
    }
    let r = call(&mut p, "t3", r#"{"same":true}"#).await;
    assert!(matches!(
        r,
        ProcessResult::Error { error } if error.contains("Doom loop detected")
    ));
}

#[tokio::test]
async fn varying_inputs_never_trip_the_guard() {
    let mut p = processor();
    for i in 0..8 {
        let r = call(&mut p, &format!("t{i}"), &format!(r#"{{"n":{i}}}"#)).await;
        assert!(matches!(r, ProcessResult::ToolCallRequired { .. }));
    }
}

#[test]
fn doom_loop_needs_the_most_recent_calls_to_match() {
    let mut p = processor();
    let same = json!({"a": 1});
    let other = json!({"a": 2});
    p.record_tool_call("t", &same);
    p.record_tool_call("t", &same);
    assert!(!p.is_doom_loop("t", &same), "only two calls so far");
    p.record_tool_call("t", &other);
    p.record_tool_call("t", &same);
    p.record_tool_call("t", &same);
    assert!(
        !p.is_doom_loop("t", &same),
        "an unrelated call breaks the run"
    );
    p.record_tool_call("t", &same);
    assert!(p.is_doom_loop("t", &same));
    assert!(!p.is_doom_loop("other-tool", &same));
    assert!(!p.is_doom_loop("t", &other));
}

#[test]
fn history_window_is_bounded_so_old_calls_age_out() {
    let mut p = processor();
    let same = json!(1);
    for _ in 0..3 {
        p.record_tool_call("t", &same);
    }
    for i in 0..10 {
        p.record_tool_call("u", &json!(i));
    }
    assert!(!p.is_doom_loop("t", &same));
}

#[test]
fn accessors_and_token_bookkeeping() {
    let mut p = processor();
    assert_eq!((p.session_id(), p.message_id()), ("s1", "m1"));
    assert_eq!(p.token_usage(), (0, 0));
    p.record_tokens(10, 5);
    p.record_tokens(1, 2);
    assert_eq!(p.token_usage(), (11, 7));
    assert_eq!(p.snapshot_id(), None);
    p.set_snapshot("snap".into());
    assert_eq!(p.snapshot_id(), Some("snap"));
}

#[test]
fn retries_are_bounded_and_back_off_exponentially() {
    let mut p = SessionProcessor::with_retries("s".into(), "m".into(), CancellationToken::new(), 2);
    assert!(p.can_retry());
    assert_eq!(p.backoff_delay(), Duration::from_millis(100));
    p.increment_retry();
    assert_eq!(p.backoff_delay(), Duration::from_millis(200));
    p.increment_retry();
    assert_eq!(p.retry_count(), 2);
    assert_eq!(p.backoff_delay(), Duration::from_millis(400));
    assert!(!p.can_retry());

    let default = processor();
    assert!(default.can_retry());
}

#[tokio::test]
async fn reset_for_retry_clears_tool_state_and_loop_history() {
    let mut p = processor();
    for i in 0..3 {
        call(&mut p, &format!("t{i}"), "{}").await;
    }
    p.reset_for_retry();
    assert!(p.tool_states().is_empty());
    assert!(!p.is_doom_loop("tool", &json!({})));
    let r = call(&mut p, "again", "{}").await;
    assert!(matches!(r, ProcessResult::ToolCallRequired { .. }));
}

#[test]
fn stream_events_use_kebab_case_tags() {
    let v = serde_json::to_value(StreamEvent::ToolCallStart {
        id: "1".into(),
        name: "n".into(),
    })
    .unwrap();
    assert_eq!(v["type"], "tool-call-start");
    let v = serde_json::to_value(StreamEvent::Finish {
        reason: FinishReason::ContentFilter,
    })
    .unwrap();
    assert_eq!(v["reason"], "content-filter");
    let back: StreamEvent =
        serde_json::from_value(json!({"type": "text-delta", "text": "x"})).unwrap();
    assert!(matches!(back, StreamEvent::TextDelta { text } if text == "x"));
}

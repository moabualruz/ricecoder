//! Regression tests for defects found while testing `SessionProcessor`.

use ricecoder_sessions::{ProcessResult, SessionProcessor, StreamEvent};
use tokio_util::sync::CancellationToken;

async fn start_and_input(
    p: &mut SessionProcessor,
    id: &str,
    name: &str,
    input: &str,
) -> ProcessResult {
    p.process_event(StreamEvent::ToolCallStart {
        id: id.into(),
        name: name.into(),
    })
    .await;
    p.process_event(StreamEvent::ToolCallInput {
        id: id.into(),
        input: input.into(),
    })
    .await
}

#[tokio::test]
async fn tool_call_required_carries_the_declared_tool_name() {
    let mut p = SessionProcessor::new("s".into(), "m".into(), CancellationToken::new());
    match start_and_input(&mut p, "t1", "grep", r#"{"q":1}"#).await {
        ProcessResult::ToolCallRequired { name, .. } => assert_eq!(name, "grep"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn identical_inputs_to_different_tools_are_not_a_doom_loop() {
    let mut p = SessionProcessor::new("s".into(), "m".into(), CancellationToken::new());
    let names = ["read", "write", "grep", "list", "glob", "edit"];
    for (i, name) in names.iter().enumerate() {
        let r = start_and_input(&mut p, &format!("t{i}"), name, r#"{"path":"a"}"#).await;
        assert!(
            matches!(r, ProcessResult::ToolCallRequired { .. }),
            "{name}: {r:?}"
        );
    }
}

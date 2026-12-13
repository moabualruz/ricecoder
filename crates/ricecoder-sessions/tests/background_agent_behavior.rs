//! Background agent lifecycle, on a paused tokio clock so no real time passes.

use ricecoder_sessions::{AgentStatus, BackgroundAgent, BackgroundAgentManager, SessionError};

fn agent(kind: &str) -> BackgroundAgent {
    BackgroundAgent::new(kind.into(), Some("task".into()))
}

#[tokio::test(start_paused = true)]
async fn a_started_agent_runs_then_completes_and_reports_an_event() {
    let m = BackgroundAgentManager::default();
    let a = agent("reviewer");
    let id = m.start_agent(a).await.unwrap();
    assert!(m.is_agent_running(&id).await);
    assert_eq!(m.get_agent_status(&id).await.unwrap(), AgentStatus::Running);
    assert!(m.get_completion_events().await.is_empty());

    assert_eq!(m.wait_for_agent(&id).await.unwrap(), AgentStatus::Completed);
    assert!(!m.is_agent_running(&id).await);
    let done = m.get_agent(&id).await.unwrap();
    assert!(done.completed_at.is_some());
    assert_eq!(done.agent_type, "reviewer");

    let events = m.get_completion_events().await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].agent_id, id);
    assert_eq!(events[0].status, AgentStatus::Completed);
    assert_eq!(
        events[0].message.as_deref(),
        Some("Agent reviewer completed successfully")
    );

    m.clear_completion_events().await;
    assert!(m.get_completion_events().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn unknown_agents_are_reported_as_agent_errors() {
    let m = BackgroundAgentManager::new();
    for result in [
        m.get_agent_status("ghost").await.map(|_| ()),
        m.get_agent("ghost").await.map(|_| ()),
        m.pause_agent("ghost").await,
        m.cancel_agent("ghost").await,
        m.wait_for_agent("ghost").await.map(|_| ()),
    ] {
        assert!(matches!(
            result,
            Err(SessionError::AgentError(msg)) if msg.contains("ghost")
        ));
    }
    assert!(!m.is_agent_running("ghost").await);
    assert!(m.list_agents().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn pausing_only_applies_to_running_agents() {
    let m = BackgroundAgentManager::new();
    let id = m.start_agent(agent("a")).await.unwrap();
    m.pause_agent(&id).await.unwrap();
    assert_eq!(
        m.get_agent_status(&id).await.unwrap(),
        AgentStatus::Cancelled
    );
    let err = m.pause_agent(&id).await.unwrap_err();
    assert!(matches!(err, SessionError::AgentError(msg) if msg.contains("Cancelled")));
}

#[tokio::test(start_paused = true)]
async fn cancelling_marks_the_agent_and_records_an_event() {
    let m = BackgroundAgentManager::new();
    let id = m.start_agent(agent("a")).await.unwrap();
    m.cancel_agent(&id).await.unwrap();
    let a = m.get_agent(&id).await.unwrap();
    assert_eq!(a.status, AgentStatus::Cancelled);
    assert!(a.completed_at.is_some());
    let events = m.get_completion_events().await;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].status, AgentStatus::Cancelled);
    assert_eq!(events[0].message.as_deref(), Some("Agent was cancelled"));
}

#[tokio::test(start_paused = true)]
async fn multiple_agents_are_tracked_independently() {
    let m = BackgroundAgentManager::new();
    let a = m.start_agent(agent("a")).await.unwrap();
    let b = m.start_agent(agent("b")).await.unwrap();
    assert_eq!(m.list_agents().await.len(), 2);
    m.cancel_agent(&a).await.unwrap();
    assert_eq!(
        m.get_agent_status(&a).await.unwrap(),
        AgentStatus::Cancelled
    );
    assert_eq!(m.wait_for_agent(&b).await.unwrap(), AgentStatus::Completed);
}

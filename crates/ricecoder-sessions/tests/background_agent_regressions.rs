//! Regression tests for defects found while testing `BackgroundAgentManager`.

use std::time::Duration;

use ricecoder_sessions::{AgentStatus, BackgroundAgent, BackgroundAgentManager};

#[tokio::test(start_paused = true)]
async fn a_cancelled_agent_stays_cancelled_after_its_task_would_have_finished() {
    let m = BackgroundAgentManager::new();
    let id = m
        .start_agent(BackgroundAgent::new("a".into(), None))
        .await
        .unwrap();
    m.cancel_agent(&id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(
        m.get_agent_status(&id).await.unwrap(),
        AgentStatus::Cancelled
    );
    let events = m.get_completion_events().await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].status, AgentStatus::Cancelled);
}

#[tokio::test(start_paused = true)]
async fn a_paused_agent_is_not_completed_behind_the_callers_back() {
    let m = BackgroundAgentManager::new();
    let id = m
        .start_agent(BackgroundAgent::new("a".into(), None))
        .await
        .unwrap();
    m.pause_agent(&id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(
        m.get_agent_status(&id).await.unwrap(),
        AgentStatus::Cancelled
    );
    assert!(m.get_completion_events().await.is_empty());
}

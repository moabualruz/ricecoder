use std::{collections::HashMap, sync::Arc};

use ricecoder_mcp::{
    config::MCPServerConfig,
    lifecycle::{ServerLifecycleInfo, ServerState},
    HealthChecker, ServerLifecycle,
};

fn cfg(id: &str, max_retries: u32) -> MCPServerConfig {
    MCPServerConfig {
        id: id.into(),
        name: id.into(),
        command: "cmd".into(),
        args: vec![],
        env: HashMap::new(),
        timeout_ms: 5000,
        auto_reconnect: true,
        max_retries,
    }
}

fn lifecycle(id: &str) -> (ServerLifecycle, Arc<HealthChecker>) {
    let hc = Arc::new(HealthChecker::new());
    (ServerLifecycle::new(cfg(id, 4), hc.clone()), hc)
}

#[test]
fn info_defaults_and_predicates() {
    let mut i = ServerLifecycleInfo::new("s".into());
    assert_eq!(i.state, ServerState::Stopped);
    assert!(!i.is_running());
    assert!(!i.has_failed());
    assert_eq!(i.uptime_ms(), None);
    i.state = ServerState::Running;
    i.started_at = Some(std::time::Instant::now());
    assert!(i.is_running());
    assert!(i.uptime_ms().is_some());
    i.state = ServerState::Failed;
    assert!(i.has_failed());
}

#[tokio::test]
async fn start_registers_with_health_checker_and_is_idempotent() {
    let (lc, hc) = lifecycle("s");
    assert!(
        !lc.check_health().await.unwrap(),
        "stopped servers report unhealthy without a probe"
    );
    assert_eq!(lc.get_uptime_ms().await, None);
    lc.start(None).await.unwrap();
    assert_eq!(lc.get_state().await, ServerState::Running);
    assert!(hc.get_availability("s").await.is_some());
    assert!(lc.get_uptime_ms().await.is_some());
    assert_eq!(lc.get_last_error().await, None);
    assert!(lc.check_health().await.unwrap());

    let started_at = lc.get_info().await.started_at;
    lc.start(Some(1)).await.unwrap();
    assert_eq!(
        lc.get_info().await.started_at,
        started_at,
        "second start is a no-op"
    );
    assert_eq!(lc.max_retries(), 4);
}

#[tokio::test]
async fn shutdown_unregisters_and_records_stop_time() {
    let (lc, hc) = lifecycle("s");
    lc.shutdown().await.unwrap();
    assert!(
        lc.get_info().await.stopped_at.is_none(),
        "stopping a stopped server does nothing"
    );
    lc.start(None).await.unwrap();
    lc.shutdown().await.unwrap();
    let info = lc.get_info().await;
    assert_eq!(info.state, ServerState::Stopped);
    assert!(info.stopped_at.is_some());
    assert!(hc.get_availability("s").await.is_none());
}

#[tokio::test]
async fn reconnect_counts_restarts_and_restores_health() {
    let (lc, hc) = lifecycle("s");
    lc.start(None).await.unwrap();
    assert!(!lc.is_disconnected().await);
    lc.reconnect().await.unwrap();
    lc.reconnect().await.unwrap();
    assert_eq!(lc.get_restart_count().await, 2);
    assert!(hc.get_availability("s").await.unwrap().is_available);
    let cloned = lc.clone();
    assert_eq!(cloned.get_restart_count().await, 2);
}

#![allow(dead_code)]
mod common;

use std::time::Duration;

use common::server_config;
use ricecoder_mcp::server_management::{ServerManager, ServerRegistration};

/// Poll the registry until the health monitor's first (immediate) tick has touched the
/// server. Fails if the registry cannot be read, which means the monitor deadlocked while
/// holding it.
async fn wait_for_first_health_check(m: &ServerManager, id: &str) -> ServerRegistration {
    for _ in 0..10_000 {
        let reg = tokio::time::timeout(Duration::from_secs(5), m.get_server(id))
            .await
            .expect("server registry deadlocked during a health check")
            .unwrap();
        if reg.health.last_error.is_some() || reg.health.connection_attempts > 0 {
            return reg;
        }
        tokio::task::yield_now().await;
    }
    panic!("health monitor never ran");
}

#[tokio::test]
async fn health_monitor_reconnection_does_not_deadlock_the_registry() {
    let m = ServerManager::new();
    m.register_server(server_config("s")).await.unwrap();
    let reg = wait_for_first_health_check(&m, "s").await;
    assert_eq!(reg.health.connection_attempts, 1);
    assert!(reg.transport.is_some());
}

#[tokio::test]
async fn health_monitor_stops_retrying_after_max_attempts() {
    let m = ServerManager::new();
    let mut cfg = server_config("s");
    cfg.max_reconnect_attempts = 0;
    m.register_server(cfg).await.unwrap();
    let reg = wait_for_first_health_check(&m, "s").await;
    assert_eq!(
        reg.health.state,
        ricecoder_mcp::server_management::ServerState::Error
    );
    assert_eq!(reg.health.last_error.as_deref(), Some("Connection lost"));
    assert_eq!(reg.health.connection_attempts, 0);
}

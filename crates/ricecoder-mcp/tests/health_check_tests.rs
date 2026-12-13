use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

use ricecoder_mcp::{
    analytics::{MCPAnalyticsAggregator, OperationType},
    error::Error,
    HealthCheckConfig, HealthChecker, HealthStatus, ServerAvailability,
};

#[test]
fn availability_flips_after_three_consecutive_failures_and_recovers() {
    let mut a = ServerAvailability::new("s".into());
    assert!(a.is_available);
    assert_eq!(a.status, HealthStatus::Unknown);
    a.mark_unhealthy();
    a.mark_unhealthy();
    assert!(a.is_available);
    assert_eq!(a.status, HealthStatus::Unhealthy);
    a.mark_unhealthy();
    assert!(!a.is_available);
    assert_eq!(a.consecutive_failures, 3);
    a.reset_failures();
    assert_eq!(a.consecutive_failures, 0);
    assert!(!a.is_available, "reset alone does not restore availability");
    a.mark_healthy();
    assert!(a.is_available);
    assert_eq!(a.status, HealthStatus::Healthy);
}

#[test]
fn default_config_values() {
    let c = HealthCheckConfig::default();
    assert_eq!(
        (c.check_interval_ms, c.timeout_ms, c.max_retries),
        (5000, 2000, 3)
    );
    assert_eq!(c.backoff_multiplier, 2.0);
    assert_eq!(c.max_backoff_ms, 60000);
}

#[tokio::test]
async fn register_check_and_unregister() {
    let hc = HealthChecker::default();
    assert!(hc.is_unavailable("s").await);
    assert!(!hc.is_disconnected("s").await);
    assert!(hc.get_availability("s").await.is_none());
    assert!(
        matches!(hc.check_health("s").await, Err(Error::ConnectionError(m)) if m.contains("not registered"))
    );

    hc.register_server("s").await;
    assert!(!hc.is_unavailable("s").await);
    assert!(hc.check_health("s").await.unwrap());
    assert_eq!(
        hc.get_availability("s").await.unwrap().status,
        HealthStatus::Healthy
    );
    assert_eq!(hc.get_health_stats().await.len(), 1);

    hc.unregister_server("s").await;
    assert!(hc.get_health_stats().await.is_empty());
}

#[tokio::test]
async fn successful_checks_are_recorded_in_analytics() {
    let analytics = Arc::new(MCPAnalyticsAggregator::new());
    let hc = HealthChecker::new().with_analytics(analytics.clone());
    hc.register_server("s").await;
    hc.check_health("s").await.unwrap();
    let d = analytics.usage_data.read().await;
    assert_eq!(d.len(), 1);
    assert!(d[0].success);
    assert!(matches!(d[0].operation_type, OperationType::HealthCheck));
    assert_eq!(d[0].server_id, "s");
}

#[tokio::test]
async fn reconnect_marks_server_healthy_on_success() {
    let hc = HealthChecker::default();
    hc.register_server("s").await;
    // drive the server to unavailable first
    {
        // three failed reconnect runs, each with a single attempt
        let one_shot = HealthChecker::with_config(HealthCheckConfig {
            max_retries: 1,
            ..Default::default()
        });
        one_shot.register_server("s").await;
        for _ in 0..3 {
            let _ = one_shot
                .reconnect_with_backoff("s", || {
                    Box::pin(async { Err(Error::ConnectionError("x".into())) })
                })
                .await;
        }
        assert!(one_shot.is_unavailable("s").await);
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        one_shot
            .reconnect_with_backoff("s", move || {
                c.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Ok(()) })
            })
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!one_shot.is_unavailable("s").await);
        assert_eq!(
            one_shot
                .get_availability("s")
                .await
                .unwrap()
                .consecutive_failures,
            0
        );
    }
}

#[tokio::test]
async fn reconnect_gives_up_after_max_retries_and_reports_failure() {
    let hc = HealthChecker::with_config(HealthCheckConfig {
        max_retries: 1,
        ..Default::default()
    });
    hc.register_server("s").await;
    let err = hc
        .reconnect_with_backoff("s", || {
            Box::pin(async { Err(Error::ServerError("down".into())) })
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ConnectionError(m) if m.contains("after 1 attempts")));
    assert_eq!(
        hc.get_availability("s").await.unwrap().status,
        HealthStatus::Unhealthy
    );
    assert_eq!(
        hc.report_failure("s").await,
        "Server 's' is unavailable after 1 consecutive failures. Please check the server status."
    );
    assert_eq!(
        hc.report_failure("ghost").await,
        "Server 'ghost' is unavailable."
    );
    // an unregistered server can still be reconnected without bookkeeping
    hc.reconnect_with_backoff("ghost", || Box::pin(async { Ok(()) }))
        .await
        .unwrap();
}

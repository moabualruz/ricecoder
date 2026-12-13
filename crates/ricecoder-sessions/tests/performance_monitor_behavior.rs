//! Metrics bookkeeping of `SessionPerformanceMonitor`.

use std::time::Duration;

use ricecoder_sessions::SessionPerformanceMonitor;

#[test]
fn a_new_session_starts_with_zeroed_metrics() {
    let m = SessionPerformanceMonitor::default();
    assert!(m.get_session_metrics("s").is_none());
    m.record_session_created("s");
    let metrics = m.get_session_metrics("s").unwrap();
    assert_eq!(metrics.session_id, "s");
    assert_eq!(metrics.message_count, 0);
    assert_eq!(metrics.total_tokens, None);
    assert_eq!(metrics.tool_invocations, 0);
    assert_eq!(metrics.created_at, metrics.last_activity);
    let g = m.get_global_stats();
    assert_eq!((g.total_sessions_created, g.total_sessions_active), (1, 1));
}

#[test]
fn response_times_are_averaged_across_messages() {
    let m = SessionPerformanceMonitor::new();
    m.record_session_created("s");
    m.record_message("s", Some(100.0));
    m.record_message("s", Some(200.0));
    m.record_message("s", Some(300.0));
    let metrics = m.get_session_metrics("s").unwrap();
    assert_eq!(metrics.message_count, 3);
    assert!((metrics.avg_response_time_ms - 200.0).abs() < 1e-9);
    assert!(metrics.last_activity >= metrics.created_at);
}

#[test]
fn tool_tokens_and_memory_are_tracked_per_session_and_globally() {
    let m = SessionPerformanceMonitor::new();
    m.record_session_created("a");
    m.record_session_created("b");
    m.record_tool_invocation("a", true);
    m.record_tool_invocation("a", false);
    m.record_tool_invocation("b", true);
    m.record_token_usage("a", 100);
    m.record_token_usage("a", 50);
    m.update_memory_usage("a", 2048);
    m.record_message("a", None);

    let a = m.get_session_metrics("a").unwrap();
    assert_eq!(a.tool_invocations, 2);
    assert_eq!(a.successful_tool_executions, 1);
    assert_eq!(a.total_tokens, Some(150));
    assert_eq!(a.memory_usage_bytes, 2048);
    assert_eq!(m.get_session_metrics("b").unwrap().total_tokens, None);

    let g = m.get_global_stats();
    assert_eq!(g.total_tool_invocations, 3);
    assert_eq!(g.successful_tool_invocations, 2);
    assert_eq!(g.total_tokens_used, 150);
    assert!((g.tool_success_rate() - 200.0 / 3.0).abs() < 1e-9);
    assert!((g.avg_tokens_per_message() - 150.0).abs() < 1e-9);
    assert_eq!(m.get_all_metrics().len(), 2);
}

#[test]
fn rates_are_zero_when_nothing_was_recorded() {
    let g = SessionPerformanceMonitor::new().get_global_stats();
    assert_eq!(g.tool_success_rate(), 0.0);
    assert_eq!(g.avg_tokens_per_message(), 0.0);
}

#[test]
fn events_for_unknown_sessions_only_touch_global_counters() {
    let m = SessionPerformanceMonitor::new();
    m.record_message("ghost", Some(5.0));
    m.record_tool_invocation("ghost", true);
    m.record_token_usage("ghost", 9);
    m.update_memory_usage("ghost", 1);
    assert!(m.get_all_metrics().is_empty());
    let g = m.get_global_stats();
    assert_eq!(g.total_messages, 1);
    assert_eq!(g.total_tokens_used, 9);
}

#[test]
fn deleting_sessions_decrements_active_count_but_never_below_zero() {
    let m = SessionPerformanceMonitor::new();
    m.record_session_created("a");
    m.record_session_deleted("a");
    assert!(m.get_session_metrics("a").is_none());
    assert_eq!(m.get_global_stats().total_sessions_active, 0);
    m.record_session_deleted("a");
    assert_eq!(m.get_global_stats().total_sessions_active, 0);
    assert_eq!(m.get_global_stats().total_sessions_created, 1);
}

#[test]
fn cleanup_removes_only_sessions_idle_longer_than_the_threshold() {
    let m = SessionPerformanceMonitor::new();
    m.record_session_created("a");
    m.record_session_created("b");
    assert_eq!(m.cleanup_inactive_sessions(Duration::from_secs(3600)), 0);
    assert_eq!(m.get_all_metrics().len(), 2);

    assert_eq!(m.cleanup_inactive_sessions(Duration::ZERO), 2);
    assert!(m.get_all_metrics().is_empty());
    let g = m.get_global_stats();
    assert_eq!(g.cleanup_sessions_removed, 2);
    assert_eq!(g.total_sessions_active, 0);
}

#[test]
fn summary_weights_response_time_by_message_count() {
    let m = SessionPerformanceMonitor::new();
    m.record_session_created("a");
    m.record_session_created("b");
    m.record_message("a", Some(100.0));
    m.record_message("b", Some(200.0));
    m.record_message("b", Some(200.0));
    m.record_tool_invocation("a", true);
    m.update_memory_usage("a", 10);
    m.update_memory_usage("b", 32);

    let s = m.get_performance_summary();
    assert_eq!(s.total_active_sessions, 2);
    assert_eq!(s.total_messages, 3);
    assert!((s.average_response_time_ms - 500.0 / 3.0).abs() < 1e-9);
    assert_eq!(s.total_tool_invocations, 1);
    assert_eq!(s.tool_success_rate, 100.0);
    assert_eq!(s.total_memory_usage_bytes, 42);
    assert_eq!(s.global_stats.total_messages, 3);

    let empty = SessionPerformanceMonitor::new().get_performance_summary();
    assert_eq!(empty.average_response_time_ms, 0.0);
}

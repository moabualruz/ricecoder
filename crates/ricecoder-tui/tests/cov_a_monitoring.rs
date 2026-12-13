use std::time::Duration;

use ricecoder_tui::monitoring::{FpsCalculator, UiPatterns};
use ricecoder_tui::{
    ComplianceStatus, MemorySafetyMonitor, MetricsCollector, MonitoringSystem, PerformanceMonitor,
    SafetyIncidentType, SafetySeverity, UsageAnalytics, UserExperienceMetrics,
};

// The crate root re-exports a different PerformanceProfiler (performance module); use monitoring's.
use ricecoder_tui::monitoring::PerformanceProfiler as DetailedProfiler;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn safety_monitor_starts_compliant() {
    let m = MemorySafetyMonitor::new();
    let r = m.perform_safety_check();
    assert_eq!(r.unsafe_operations_count, 0);
    assert_eq!(r.memory_violations_count, 0);
    assert_eq!(r.total_incidents, 0);
    assert_eq!(r.critical_incidents, 0);
    assert!(matches!(m.compliance_status(), ComplianceStatus::Compliant));
}

#[test]
fn safety_monitor_unsafe_operation_is_noncompliant() {
    let m = MemorySafetyMonitor::new();
    m.record_unsafe_operation("raw ptr".into());
    let r = m.perform_safety_check();
    assert_eq!(r.unsafe_operations_count, 1);
    assert_eq!(r.total_incidents, 1);
    assert_eq!(r.critical_incidents, 0);
    match m.compliance_status() {
        ComplianceStatus::NonCompliant(msg) => assert_eq!(msg, "Unsafe operations detected"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn safety_monitor_memory_violation_takes_precedence() {
    let m = MemorySafetyMonitor::new();
    m.record_unsafe_operation("a".into());
    m.record_memory_violation("b".into());
    let r = m.perform_safety_check();
    assert_eq!(r.memory_violations_count, 1);
    assert_eq!(r.total_incidents, 2);
    assert_eq!(r.critical_incidents, 1);
    match m.compliance_status() {
        ComplianceStatus::NonCompliant(msg) => assert_eq!(msg, "Memory violations detected"),
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn safety_monitor_critical_incident_alone_is_noncompliant() {
    let m = MemorySafetyMonitor::new();
    m.record_incident(
        SafetyIncidentType::ResourceLeak,
        "fd leak".into(),
        SafetySeverity::Critical,
    );
    m.record_incident(
        SafetyIncidentType::ThreadSafetyIssue,
        "race".into(),
        SafetySeverity::Low,
    );
    m.record_incident(
        SafetyIncidentType::UnsafeCodeDetected,
        "x".into(),
        SafetySeverity::Medium,
    );
    let r = m.perform_safety_check();
    assert_eq!(r.total_incidents, 3);
    assert_eq!(r.critical_incidents, 1);
    assert_eq!(r.unsafe_operations_count, 0);
    match m.compliance_status() {
        ComplianceStatus::NonCompliant(msg) => {
            assert_eq!(msg, "Critical safety incidents detected")
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn safety_monitor_keeps_last_100_incidents() {
    let m = MemorySafetyMonitor::new();
    m.record_incident(
        SafetyIncidentType::MemoryViolation,
        "oldest critical".into(),
        SafetySeverity::Critical,
    );
    for i in 0..120 {
        m.record_incident(
            SafetyIncidentType::ResourceLeak,
            format!("low {i}"),
            SafetySeverity::Low,
        );
    }
    let r = m.perform_safety_check();
    assert_eq!(r.total_incidents, 100);
    assert_eq!(r.critical_incidents, 0, "critical incident was evicted");
    assert!(matches!(m.compliance_status(), ComplianceStatus::Compliant));
}

#[test]
fn ux_response_times_average_and_cap() {
    let mut u = UserExperienceMetrics::new();
    assert!(u.average_response_time("open").is_none());
    u.record_response_time("open", ms(10));
    u.record_response_time("open", ms(30));
    u.record_response_time("save", ms(7));
    assert_eq!(u.average_response_time("open"), Some(ms(20)));
    assert_eq!(u.average_response_time("save"), Some(ms(7)));
    assert!(u.average_response_time("none").is_none());

    let mut capped = UserExperienceMetrics::new();
    capped.record_response_time("first", ms(1));
    for _ in 0..1000 {
        capped.record_response_time("rest", ms(1));
    }
    assert!(capped.average_response_time("first").is_none());
    assert_eq!(capped.average_response_time("rest"), Some(ms(1)));
}

#[test]
fn ux_error_rates() {
    let mut u = UserExperienceMetrics::new();
    assert!(u.error_rate("op").is_none());
    u.record_operation_result("op", true);
    u.record_operation_result("op", false);
    u.record_operation_result("op", true);
    u.record_operation_result("op", false);
    assert_eq!(u.error_rate("op"), Some(0.5));
    u.record_operation_result("clean", true);
    assert_eq!(u.error_rate("clean"), Some(0.0));
}

#[test]
fn ux_satisfaction_filters_range_and_caps() {
    let mut u = UserExperienceMetrics::new();
    assert!(u.average_satisfaction().is_none());
    u.record_satisfaction(0.5);
    u.record_satisfaction(5.5);
    u.record_satisfaction(f64::NAN);
    assert!(u.average_satisfaction().is_none());
    u.record_satisfaction(1.0);
    u.record_satisfaction(5.0);
    u.record_satisfaction(3.0);
    assert_eq!(u.average_satisfaction(), Some(3.0));

    let mut capped = UserExperienceMetrics::new();
    capped.record_satisfaction(1.0);
    for _ in 0..100 {
        capped.record_satisfaction(5.0);
    }
    assert_eq!(capped.average_satisfaction(), Some(5.0));
}

#[test]
fn ux_workflows_completion_rate() {
    let mut u = UserExperienceMetrics::new();
    assert!(u.workflow_completion_rate("w").is_none());
    let t = u.start_workflow("w", 3);
    u.complete_workflow(t, 3);
    let mut t = u.start_workflow("w", 4);
    t.record_error();
    t.record_error();
    u.complete_workflow(t, 2);
    let t = u.start_workflow("other", 1);
    u.complete_workflow(t, 1);
    assert_eq!(u.workflow_completion_rate("w"), Some(0.5));
    assert_eq!(u.workflow_completion_rate("other"), Some(1.0));
    assert!(u.workflow_completion_rate("missing").is_none());
}

#[test]
fn ux_report_aggregates_everything() {
    let mut u = UserExperienceMetrics::new();
    u.record_response_time("a", ms(10));
    u.record_response_time("a", ms(20));
    u.record_operation_result("a", false);
    u.record_operation_result("a", true);
    u.record_satisfaction(4.0);
    u.record_feature_adoption("f1");
    u.record_feature_adoption("f1");
    u.record_feature_adoption("f2");
    let t = u.start_workflow("w", 2);
    u.complete_workflow(t, 2);
    let r = u.generate_report();
    assert_eq!(r.average_response_times["a"], ms(15));
    assert_eq!(r.error_rates["a"], 0.5);
    assert_eq!(r.average_satisfaction, Some(4.0));
    assert_eq!(r.feature_adoption_count, 2);
    assert_eq!(r.workflow_completion_rates["w"], 1.0);
}

#[test]
fn performance_monitor_empty() {
    let p = PerformanceMonitor::new();
    assert!(p.current_fps().is_none());
    assert!(p.average_render_time().is_none());
    assert!(p.peak_memory_usage().is_none());
    assert!(p.current_memory_usage().is_none());
    let r = p.generate_report();
    assert_eq!(r.total_frames, 0);
    assert_eq!(r.memory_samples, 0);
}

#[test]
fn performance_monitor_frames_and_memory() {
    let mut p = PerformanceMonitor::new();
    p.record_frame_render(ms(10));
    assert!(p.current_fps().is_none(), "needs two frames for fps");
    p.record_frame_render(ms(20));
    p.record_frame_render(ms(30));
    assert_eq!(p.average_render_time(), Some(ms(20)));
    let fps = p.current_fps().expect("fps after multiple frames");
    assert!(fps > 0.0);
    p.record_memory_usage(100);
    p.record_memory_usage(900);
    p.record_memory_usage(300);
    assert_eq!(p.peak_memory_usage(), Some(900));
    assert_eq!(p.current_memory_usage(), Some(300));
    let r = p.generate_report();
    assert_eq!(r.total_frames, 3);
    assert_eq!(r.memory_samples, 3);
    assert_eq!(r.average_render_time, Some(ms(20)));
    assert_eq!(r.peak_memory_usage, Some(900));
    assert_eq!(r.current_memory_usage, Some(300));
}

#[test]
fn performance_monitor_sample_limit() {
    let mut p = PerformanceMonitor::new();
    p.record_frame_render(ms(1000));
    for _ in 0..1000 {
        p.record_frame_render(ms(2));
    }
    for i in 0..1001 {
        p.record_memory_usage(i);
    }
    let r = p.generate_report();
    assert_eq!(r.total_frames, 1000);
    assert_eq!(p.average_render_time(), Some(ms(2)));
    assert_eq!(r.memory_samples, 1000);
    assert_eq!(p.peak_memory_usage(), Some(1000));
}

#[test]
fn fps_calculator_smooths_after_two_frames() {
    let mut f = FpsCalculator::new();
    assert!(f.current_fps().is_none());
    f.record_frame();
    assert!(f.current_fps().is_none());
    f.record_frame();
    let first = f.current_fps().unwrap();
    assert!(first > 0.0);
    f.record_frame();
    assert!(f.current_fps().unwrap() > 0.0);
}

#[test]
fn analytics_records_actions_contexts_and_report() {
    let mut a = UsageAnalytics::new();
    a.record_action("open", Some("editor"));
    a.record_action("open", Some("editor"));
    a.record_action("open", Some("sidebar"));
    a.record_action("save", None);
    let r = a.generate_report();
    assert_eq!(r.total_actions, 4);
    assert_eq!(r.unique_actions, 2);
    assert_eq!(r.unique_features_used, 2);
    assert_eq!(r.total_sessions, 0);
    assert_eq!(r.average_session_duration, Duration::ZERO);
    assert_eq!(r.most_used_actions[0], ("open".to_string(), 3));
    assert_eq!(r.most_used_actions[1], ("save".to_string(), 1));
    assert!(r.session_durations.is_empty());
}

#[test]
fn analytics_most_used_limited_to_five() {
    let mut a = UsageAnalytics::new();
    for i in 0..8 {
        for _ in 0..=i {
            a.record_action(&format!("act{i}"), None);
        }
    }
    let r = a.generate_report();
    assert_eq!(r.unique_actions, 8);
    assert_eq!(r.most_used_actions.len(), 5);
    let names: Vec<&str> = r
        .most_used_actions
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(names, ["act7", "act6", "act5", "act4", "act3"]);
}

#[test]
fn analytics_sessions() {
    let mut a = UsageAnalytics::new();
    a.end_session();
    a.start_session();
    a.record_action("x", None);
    a.record_action("y", None);
    a.end_session();
    a.end_session();
    a.start_session();
    let r = a.generate_report();
    assert_eq!(r.total_sessions, 2);
    assert_eq!(r.session_durations.len(), 1);
}

#[test]
fn analytics_anonymous_collection_lifecycle() {
    let mut a = UsageAnalytics::new();
    assert!(!a.is_anonymous_collection_enabled());
    assert!(a.get_anonymous_statistics().is_none());
    assert!(a.export_anonymous_statistics().is_none());
    a.record_error("ignored");
    a.update_performance_metrics(1.0, 2.0, 3.0);
    assert!(a.get_anonymous_statistics().is_none());

    a.enable_anonymous_collection("1.2.3", "linux-x86_64");
    assert!(a.is_anonymous_collection_enabled());
    for act in [
        "mode_switch",
        "command_palette",
        "command_palette",
        "file_open",
        "file_save",
        "search",
        "other",
    ] {
        a.record_action(act, None);
    }
    a.record_error("io");
    a.record_error("io");
    a.record_error("net");
    a.update_performance_metrics(59.5, 4.25, 128.0);
    a.end_session();

    let s = a.get_anonymous_statistics().unwrap();
    assert_eq!(s.app_version, "1.2.3");
    assert_eq!(s.platform, "linux-x86_64");
    assert!(!s.session_id.is_empty());
    assert_eq!(s.performance_metrics.total_actions, 7);
    assert_eq!(s.performance_metrics.avg_fps, 59.5);
    assert_eq!(s.performance_metrics.avg_render_time_ms, 4.25);
    assert_eq!(s.performance_metrics.peak_memory_mb, 128.0);
    assert_eq!(s.ui_patterns.mode_switches, 1);
    assert_eq!(s.ui_patterns.command_palette_uses, 2);
    assert_eq!(s.ui_patterns.file_operations, 2);
    assert_eq!(s.ui_patterns.search_operations, 1);
    assert_eq!(s.feature_usage["command_palette"], 2);
    assert_eq!(s.error_counts["io"], 2);
    assert_eq!(s.error_counts["net"], 1);

    let json = a.export_anonymous_statistics().unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["app_version"], "1.2.3");
    assert_eq!(v["ui_patterns"]["file_operations"], 2);
    let parsed: UiPatterns = serde_json::from_value(v["ui_patterns"].clone()).unwrap();
    assert_eq!(parsed.search_operations, 1);

    a.disable_anonymous_collection();
    assert!(!a.is_anonymous_collection_enabled());
    assert!(a.get_anonymous_statistics().is_none());
}

#[test]
fn metrics_collector_snapshot() {
    let mut m = MetricsCollector::new();
    assert!(m.get_snapshot().is_empty());
    m.increment_counter("c");
    m.increment_counter("c");
    m.set_gauge("g", 1.5);
    m.set_gauge("g", 2.5);
    m.record_histogram("h", 2.0);
    m.record_histogram("h", 6.0);
    m.record_histogram("h", 4.0);
    let s = m.get_snapshot();
    assert_eq!(s["counter.c"], 2.0);
    assert_eq!(s["gauge.g"], 2.5);
    assert_eq!(s["histogram.h.avg"], 4.0);
    assert_eq!(s["histogram.h.min"], 2.0);
    assert_eq!(s["histogram.h.max"], 6.0);
    assert_eq!(s.len(), 5);
}

#[test]
fn metrics_collector_record_metric_and_histogram_cap() {
    let mut m = MetricsCollector::new();
    m.record_metric("lat", 10.0);
    m.record_metric("lat", 20.0);
    let s = m.get_snapshot();
    assert_eq!(s["gauge.lat_latest"], 20.0);
    assert_eq!(s["histogram.lat.avg"], 15.0);

    let mut capped = MetricsCollector::new();
    capped.record_histogram("h", 1_000_000.0);
    for _ in 0..1000 {
        capped.record_histogram("h", 1.0);
    }
    let s = capped.get_snapshot();
    assert_eq!(s["histogram.h.max"], 1.0);
    assert_eq!(s["histogram.h.avg"], 1.0);
}

#[test]
fn detailed_profiler_profile_lifecycle() {
    let mut p = DetailedProfiler::new();
    assert!(p.end_profile("nope").is_none());
    p.checkpoint("nope", "cp");
    p.start_profile("load");
    p.checkpoint("load", "parsed");
    p.checkpoint("load", "rendered");
    assert_eq!(p.get_stats().active_profiles, 1);
    let done = p.end_profile("load").unwrap();
    assert_eq!(done.name, "load");
    let names: Vec<&str> = done.checkpoints.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["start", "parsed", "rendered"]);
    assert_eq!(done.checkpoints[0].1, Duration::ZERO);
    assert_eq!(done.memory_peak, 0);
    assert_eq!(done.memory_avg, 0);
    assert!(p.end_profile("load").is_none());
    let s = p.get_stats();
    assert_eq!(s.total_profiles, 1);
    assert_eq!(s.active_profiles, 0);
    assert_eq!(s.slowest_profile.as_deref(), Some("load"));
}

#[test]
fn detailed_profiler_stats_and_flame_graph() {
    let mut p = DetailedProfiler::new();
    let s = p.get_stats();
    assert_eq!(s.total_profiles, 0);
    assert_eq!(s.average_duration, Duration::ZERO);
    assert!(s.slowest_profile.is_none());
    assert_eq!(p.export_flame_graph(), "");

    p.start_profile("a");
    p.checkpoint("a", "mid");
    p.end_profile("a").unwrap();
    p.start_profile("b");
    p.end_profile("b").unwrap();
    assert_eq!(p.get_stats().total_profiles, 2);
    let flame = p.export_flame_graph();
    let lines: Vec<&str> = flame.lines().collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "start 0");
    assert!(lines[1].starts_with("mid "));
    assert_eq!(lines[2], "start 0");
    for l in lines {
        let n = l.rsplit(' ').next().unwrap();
        n.parse::<u128>().unwrap();
    }
}

#[test]
fn monitoring_system_disabled_ignores_events() {
    let mut s = MonitoringSystem::default();
    s.set_enabled(false);
    s.record_frame_render(ms(5));
    s.record_user_action("open", None);
    s.record_memory_usage(10);
    let r = s.generate_report();
    assert_eq!(r.performance.total_frames, 0);
    assert_eq!(r.performance.memory_samples, 0);
    assert_eq!(r.analytics.total_actions, 0);
    assert!(r.metrics.is_empty());
    s.set_enabled(true);
    s.record_user_action("open", Some("ctx"));
    assert_eq!(s.generate_report().analytics.total_actions, 1);
}

#[test]
fn monitoring_system_records_and_exports() {
    let mut s = MonitoringSystem::new();
    s.record_frame_render(ms(10));
    s.record_frame_render(ms(30));
    s.record_user_action("open", None);
    s.record_user_action("open", Some("x"));
    s.record_user_action("save", None);
    s.record_memory_usage(2048);
    s.ux_metrics_mut().record_satisfaction(5.0);
    s.analytics_mut().start_session();
    s.performance_mut().record_memory_usage(4096);

    assert_eq!(s.performance().peak_memory_usage(), Some(4096));
    assert_eq!(s.analytics().generate_report().total_actions, 3);
    assert_eq!(s.metrics().get_snapshot()["counter.user_actions"], 3.0);
    assert_eq!(s.ux_metrics().average_satisfaction(), Some(5.0));
    assert!(std::sync::Arc::ptr_eq(s.profiler(), s.profiler_arc()));
    s.profiler().write().unwrap().start_profile("p");
    assert_eq!(
        s.profiler_arc().read().unwrap().get_stats().active_profiles,
        1
    );

    let m = s.export_metrics();
    assert_eq!(m["usage.total_actions"], 3);
    assert_eq!(m["usage.unique_features"], 2);
    assert_eq!(m["performance.avg_render_time_ms"], 20);
    assert!(m["performance.fps"].as_f64().unwrap() > 0.0);
    assert_eq!(m["system.counter.user_actions"], 3.0);
    assert_eq!(m["system.gauge.frame_render_time_latest"], 30000.0);
    assert_eq!(m["system.histogram.memory_usage.max"], 2048.0);
}

#[test]
fn monitoring_system_export_without_frames_omits_performance() {
    let s = MonitoringSystem::new();
    let m = s.export_metrics();
    assert!(!m.contains_key("performance.fps"));
    assert!(!m.contains_key("performance.avg_render_time_ms"));
    assert_eq!(m["usage.total_actions"], 0);
}

fn populated_report() -> ricecoder_tui::MonitoringReport {
    let mut s = MonitoringSystem::new();
    s.record_frame_render(ms(12));
    s.record_frame_render(ms(14));
    s.record_user_action("open", None);
    s.record_user_action("open", None);
    s.record_user_action("save", None);
    s.record_memory_usage(3 * 1024 * 1024);
    s.analytics_mut().start_session();
    s.analytics_mut().end_session();
    {
        let ux = s.ux_metrics_mut();
        ux.record_response_time("load", ms(40));
        ux.record_operation_result("load", false);
        ux.record_operation_result("load", true);
        ux.record_satisfaction(4.0);
        ux.record_feature_adoption("diff");
    }
    s.generate_report()
}

#[test]
fn report_to_text_contains_all_sections() {
    let text = populated_report().to_text();
    assert!(text.starts_with("# RiceCoder TUI Monitoring Report\n\n"));
    assert!(text.contains("## Performance Metrics\n"));
    assert!(text.contains("- FPS: "));
    assert!(text.contains("- Average Render Time: 13.00ms\n"));
    assert!(text.contains("- Peak Memory: 3.00MB\n"));
    assert!(text.contains("- Total Frames: 2\n"));
    assert!(text.contains("- Total Actions: 3\n"));
    assert!(text.contains("- Unique Actions: 2\n"));
    assert!(text.contains("- Features Used: 2\n"));
    assert!(text.contains("- Sessions: 1\n"));
    assert!(text.contains("- Avg Session Duration: "));
    assert!(text.contains("## Most Used Actions\n- open: 2\n- save: 1\n"));
    assert!(text.contains("- load response time: 40.00ms\n"));
    assert!(text.contains("- load error rate: 50.00%\n"));
    assert!(text.contains("- Average satisfaction: 4.0/5\n"));
    assert!(text.contains("- Features adopted: 1\n"));
    assert!(text.contains("## System Metrics\n"));
    assert!(text.contains("- counter.user_actions: 3.00\n"));
}

#[test]
fn report_to_text_for_empty_system_omits_optional_lines() {
    let text = MonitoringSystem::new().generate_report().to_text();
    assert!(!text.contains("- FPS:"));
    assert!(!text.contains("Average Render Time"));
    assert!(!text.contains("Peak Memory"));
    assert!(!text.contains("## Most Used Actions"));
    assert!(!text.contains("Average satisfaction"));
    assert!(text.contains("- Total Frames: 0\n"));
    assert!(text.contains("- Features adopted: 0\n"));
}

#[test]
fn report_to_json_roundtrips_values() {
    let json = populated_report().to_json().unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["performance"]["total_frames"], 2);
    assert_eq!(v["performance"]["peak_memory_usage"], 3 * 1024 * 1024);
    assert_eq!(v["analytics"]["total_actions"], 3);
    assert_eq!(v["analytics"]["most_used_actions"][0][0], "open");
    assert_eq!(v["ux_metrics"]["feature_adoption_count"], 1);
    assert_eq!(v["ux_metrics"]["error_rates"]["load"], 0.5);
    assert_eq!(v["metrics"]["counter.user_actions"], 3.0);
    assert!(v["timestamp"].is_object());
}

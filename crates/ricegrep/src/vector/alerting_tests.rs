use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::vector::observability::{VectorResourceSnapshot, VectorTelemetry};

fn empty_snapshot() -> VectorTelemetrySnapshot {
    VectorTelemetrySnapshot {
        embeddings_total: 0,
        avg_embedding_latency_ns: None,
        qdrant_calls: 0,
        avg_qdrant_latency_ns: None,
        last_error: None,
        cache_hits: 0,
        cache_misses: 0,
        index_size_bytes: None,
        index_build_duration_seconds: None,
        resource_snapshot: None,
    }
}

fn rule(name: &'static str, op: ComparisonOp, threshold: f64, secs: u64) -> AlertRule {
    AlertRule {
        name,
        description: "test rule",
        severity: AlertSeverity::Warning,
        metric: MetricKind::CpuUsagePercent,
        operator: op,
        threshold,
        duration: Duration::from_secs(secs),
    }
}

fn cpu_snapshot(cpu: f64) -> VectorTelemetrySnapshot {
    let mut snapshot = empty_snapshot();
    snapshot.resource_snapshot = Some(VectorResourceSnapshot {
        cpu_percent: cpu,
        memory_used_bytes: 2048,
        disk_used_bytes: 4096,
        network_sent_bytes: 10,
        network_received_bytes: 20,
    });
    snapshot
}

#[test]
fn comparison_operators_respect_boundaries() {
    assert!(ComparisonOp::GreaterThan.matches(2.0, 1.0));
    assert!(!ComparisonOp::GreaterThan.matches(1.0, 1.0));
    assert!(ComparisonOp::GreaterEqual.matches(1.0, 1.0));
    assert!(!ComparisonOp::GreaterEqual.matches(0.9, 1.0));
    assert!(ComparisonOp::LessThan.matches(0.5, 1.0));
    assert!(!ComparisonOp::LessThan.matches(1.0, 1.0));
    assert!(ComparisonOp::LessEqual.matches(1.0, 1.0));
    assert!(!ComparisonOp::LessEqual.matches(1.1, 1.0));
}

#[test]
fn rule_without_value_never_matches() {
    let r = rule("NoValue", ComparisonOp::LessThan, 100.0, 0);
    assert!(!r.evaluate(None));
    assert!(r.evaluate(Some(1.0)));
}

#[test]
fn metric_kind_display_labels_are_stable() {
    let expected = [
        (
            MetricKind::AvgEmbeddingLatencySeconds,
            "embedding_latency_seconds",
        ),
        (
            MetricKind::AvgQdrantLatencySeconds,
            "qdrant_latency_seconds",
        ),
        (MetricKind::CpuUsagePercent, "cpu_usage_percent"),
        (MetricKind::MemoryUsageBytes, "memory_usage_bytes"),
        (MetricKind::DiskUsageBytes, "disk_usage_bytes"),
        (MetricKind::NetworkSentBytes, "network_sent_bytes"),
        (MetricKind::NetworkReceivedBytes, "network_received_bytes"),
        (MetricKind::CacheMissRate, "cache_miss_rate"),
        (
            MetricKind::IndexBuildDurationSeconds,
            "index_build_duration_seconds",
        ),
        (MetricKind::IndexSizeBytes, "index_size_bytes"),
        (MetricKind::BenchmarkMrr, "benchmark_mrr"),
    ];
    for (kind, label) in expected {
        assert_eq!(kind.to_string(), label);
    }
}

#[test]
fn metric_value_maps_every_metric() {
    let mut snapshot = cpu_snapshot(42.5);
    snapshot.avg_embedding_latency_ns = Some(2_000_000_000);
    snapshot.avg_qdrant_latency_ns = Some(500_000_000);
    snapshot.cache_hits = 3;
    snapshot.cache_misses = 1;
    snapshot.index_size_bytes = Some(777);
    snapshot.index_build_duration_seconds = Some(12.5);

    assert_eq!(
        snapshot.metric_value(MetricKind::AvgEmbeddingLatencySeconds),
        Some(2.0)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::AvgQdrantLatencySeconds),
        Some(0.5)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::CpuUsagePercent),
        Some(42.5)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::MemoryUsageBytes),
        Some(2048.0)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::DiskUsageBytes),
        Some(4096.0)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::NetworkSentBytes),
        Some(10.0)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::NetworkReceivedBytes),
        Some(20.0)
    );
    assert_eq!(snapshot.metric_value(MetricKind::CacheMissRate), Some(0.25));
    assert_eq!(
        snapshot.metric_value(MetricKind::IndexBuildDurationSeconds),
        Some(12.5)
    );
    assert_eq!(
        snapshot.metric_value(MetricKind::IndexSizeBytes),
        Some(777.0)
    );
    assert_eq!(snapshot.metric_value(MetricKind::BenchmarkMrr), None);
}

#[test]
fn metric_value_is_none_without_data() {
    let snapshot = empty_snapshot();
    for kind in [
        MetricKind::AvgEmbeddingLatencySeconds,
        MetricKind::AvgQdrantLatencySeconds,
        MetricKind::CpuUsagePercent,
        MetricKind::MemoryUsageBytes,
        MetricKind::DiskUsageBytes,
        MetricKind::NetworkSentBytes,
        MetricKind::NetworkReceivedBytes,
        MetricKind::CacheMissRate,
        MetricKind::IndexBuildDurationSeconds,
        MetricKind::IndexSizeBytes,
    ] {
        assert_eq!(snapshot.metric_value(kind), None, "{kind}");
    }
}

#[test]
fn pending_rule_fires_only_after_duration_elapses() {
    let engine = AlertEngine::new(vec![rule("Slow", ComparisonOp::GreaterThan, 50.0, 10)]);
    let start = Instant::now();
    let hot = cpu_snapshot(90.0);

    assert!(engine.evaluate(&hot, start).is_empty());
    assert_eq!(
        engine.summary_for("Slow").unwrap().state,
        AlertState::Pending
    );

    assert!(engine
        .evaluate(&hot, start + Duration::from_secs(5))
        .is_empty());
    assert_eq!(
        engine.summary_for("Slow").unwrap().state,
        AlertState::Pending
    );

    let events = engine.evaluate(&hot, start + Duration::from_secs(11));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].state, AlertState::Firing);
    assert_eq!(events[0].value, Some(90.0));
    assert!(events[0].message.contains("Slow"));
    assert_eq!(
        engine.summary_for("Slow").unwrap().state,
        AlertState::Firing
    );
}

#[test]
fn pending_rule_resolves_when_condition_clears() {
    let engine = AlertEngine::new(vec![rule("Flap", ComparisonOp::GreaterThan, 50.0, 30)]);
    let start = Instant::now();
    engine.evaluate(&cpu_snapshot(90.0), start);
    let events = engine.evaluate(&cpu_snapshot(10.0), start + Duration::from_secs(1));
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].state, AlertState::Resolved);
}

#[test]
fn firing_rule_resolves_then_goes_inactive_or_pending() {
    let engine = AlertEngine::new(vec![rule("Cycle", ComparisonOp::GreaterThan, 50.0, 0)]);
    let t0 = Instant::now();
    let fired = engine.evaluate(&cpu_snapshot(90.0), t0);
    assert_eq!(fired[0].state, AlertState::Firing);
    assert!(engine.evaluate(&cpu_snapshot(90.0), t0).is_empty());

    let resolved = engine.evaluate(&cpu_snapshot(1.0), t0);
    assert_eq!(resolved[0].state, AlertState::Resolved);

    assert!(engine.evaluate(&cpu_snapshot(1.0), t0).is_empty());
    assert_eq!(
        engine.summary_for("Cycle").unwrap().state,
        AlertState::Inactive
    );

    engine.evaluate(&cpu_snapshot(90.0), t0);
    engine.evaluate(&cpu_snapshot(1.0), t0);
    assert!(engine.evaluate(&cpu_snapshot(90.0), t0).is_empty());
    assert_eq!(
        engine.summary_for("Cycle").unwrap().state,
        AlertState::Pending
    );
}

#[test]
fn unknown_rule_names_are_ignored() {
    let engine = AlertEngine::new(vec![rule("Known", ComparisonOp::GreaterThan, 1.0, 0)]);
    assert!(engine.acknowledge("Nope", None).is_none());
    assert!(engine.resolve("Nope", None, None).is_none());
    assert!(engine.summary_for("Nope").is_none());
    assert_eq!(engine.summaries().len(), 1);
}

#[test]
fn resolve_without_note_uses_default_and_actor_acknowledges() {
    let engine = AlertEngine::new(vec![rule("R", ComparisonOp::GreaterThan, 1.0, 0)]);
    let event = engine.resolve("R", None, Some("alice".into())).unwrap();
    assert_eq!(event.note.as_deref(), Some("resolved manually"));
    assert_eq!(event.actor.as_deref(), Some("alice"));
    assert!(event.message.contains("[actor=alice]"));
    assert!(event.message.contains("(note: resolved manually)"));
    let summary = engine.summary_for("R").unwrap();
    assert!(summary.acknowledged);
    assert_eq!(summary.acknowledged_by.as_deref(), Some("alice"));
    assert_eq!(summary.acknowledged_at, summary.resolved_at);
}

#[test]
fn manager_default_rules_report_inactive_summaries() {
    let manager = AlertManager::new(Arc::new(VectorTelemetry::default()));
    let summaries = manager.current_summary();
    let names: Vec<_> = summaries.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "HighEmbeddingLatency",
            "HighQdrantLatency",
            "HighCpuUsage",
            "HighMemoryUsage",
            "IndexBuildSlow",
            "CacheMissRateHigh"
        ]
    );
    assert!(summaries.iter().all(|s| s.state == AlertState::Inactive));
    let memory = summaries
        .iter()
        .find(|s| s.name == "HighMemoryUsage")
        .unwrap();
    assert_eq!(memory.severity, AlertSeverity::Critical);
    assert_eq!(memory.threshold, Some(1.5 * 1024.0 * 1024.0 * 1024.0));
}

#[test]
fn manager_check_alerts_moves_hot_metric_to_pending() {
    let telemetry = Arc::new(VectorTelemetry::default());
    for _ in 0..4 {
        telemetry.record_cache_miss();
    }
    telemetry.record_cache_hit();
    let manager = AlertManager::new(telemetry);
    let summaries = manager.check_alerts();
    let cache = summaries
        .iter()
        .find(|s| s.name == "CacheMissRateHigh")
        .unwrap();
    assert_eq!(cache.state, AlertState::Pending);
    assert_eq!(cache.value, Some(0.8));
    let cpu = summaries.iter().find(|s| s.name == "HighCpuUsage").unwrap();
    assert_eq!(cpu.state, AlertState::Inactive);
}

#[test]
fn manager_acknowledge_and_resolve_update_summary() {
    let manager = AlertManager::new(Arc::new(VectorTelemetry::default()));
    let acked = manager
        .acknowledge_alert("HighCpuUsage", Some("bob".into()))
        .unwrap();
    assert!(acked.acknowledged);
    assert_eq!(acked.acknowledged_by.as_deref(), Some("bob"));

    let resolved = manager
        .resolve_alert("HighCpuUsage", Some("fixed".into()), None)
        .unwrap();
    assert_eq!(resolved.state, AlertState::Resolved);
    assert_eq!(resolved.resolution_note.as_deref(), Some("fixed"));

    assert!(manager.acknowledge_alert("Missing", None).is_none());
    assert!(manager.resolve_alert("Missing", None, None).is_none());
}

#[derive(Default)]
struct Recorder {
    notified: Mutex<Vec<(String, AlertState, String)>>,
    remediated: Mutex<Vec<String>>,
}

impl Notifier for Arc<Recorder> {
    fn notify(&self, event: &AlertEvent) {
        self.notified.lock().unwrap().push((
            event.name.clone(),
            event.state,
            event.message.clone(),
        ));
    }
}

impl RemediationHandler for Arc<Recorder> {
    fn remediate(&self, event: &AlertEvent) {
        self.remediated.lock().unwrap().push(event.name.clone());
    }
}

fn recording_manager(recorder: &Arc<Recorder>) -> AlertManager {
    let mut manager = AlertManager::new(Arc::new(VectorTelemetry::default()));
    manager.notifiers = vec![Arc::new(recorder.clone())];
    manager.remediators = vec![Arc::new(recorder.clone())];
    manager
}

#[test]
fn dispatch_notifies_on_firing_and_resolved_but_remediates_only_firing() {
    let recorder = Arc::new(Recorder::default());
    let manager = recording_manager(&recorder);

    manager.fire_custom_alert(
        "Custom",
        AlertSeverity::Critical,
        MetricKind::BenchmarkMrr,
        Some(0.1),
        0.5,
        None,
    );
    manager.resolve_alert("HighCpuUsage", None, None);

    let event_state = |state| AlertEvent {
        name: "Quiet".into(),
        severity: AlertSeverity::Info,
        state,
        metric: MetricKind::CpuUsagePercent,
        value: None,
        threshold: 0.0,
        message: String::new(),
        note: None,
        actor: None,
    };
    manager.dispatch_event(&event_state(AlertState::Pending));
    manager.dispatch_event(&event_state(AlertState::Inactive));

    let notified = recorder.notified.lock().unwrap();
    assert_eq!(notified.len(), 2);
    assert_eq!(
        (notified[0].0.as_str(), notified[0].1),
        ("Custom", AlertState::Firing)
    );
    assert_eq!(notified[0].2, "custom alert Custom");
    assert_eq!(
        (notified[1].0.as_str(), notified[1].1),
        ("HighCpuUsage", AlertState::Resolved)
    );
    assert_eq!(
        *recorder.remediated.lock().unwrap(),
        vec!["Custom".to_string()]
    );
}

#[test]
fn custom_alert_message_prefers_note() {
    let recorder = Arc::new(Recorder::default());
    let manager = recording_manager(&recorder);
    manager.fire_custom_alert(
        "C",
        AlertSeverity::Info,
        MetricKind::BenchmarkMrr,
        None,
        1.0,
        Some("with note".into()),
    );
    assert_eq!(recorder.notified.lock().unwrap()[0].2, "with note");
}

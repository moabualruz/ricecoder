use std::path::PathBuf;
use std::sync::Arc;

use tempfile::tempdir;

use super::*;
use crate::chunking::{Chunk, ChunkMetadata, LanguageKind};
use crate::lexical::Bm25IndexBuilder;
use crate::vector::alerting::AlertState;
use crate::vector::observability::VectorTelemetry;

fn result(mode: BenchmarkMode, mrr: f64) -> BenchmarkResult {
    BenchmarkResult {
        mode,
        recall_at_k: 1.0,
        precision_at_k: 1.0,
        mrr,
        ndcg: 1.0,
        median_latency_ms: 1.0,
        throughput_qps: 1.0,
        duration_ms: 1.0,
        total_queries: 1,
    }
}

fn record(mode: BenchmarkMode, mrr: f64) -> BenchmarkRecord {
    BenchmarkRecord {
        timestamp: Utc::now(),
        mode,
        result: result(mode, mrr),
    }
}

fn chunk(id: u64, text: &str) -> Chunk {
    let tokens: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let metadata = ChunkMetadata {
        chunk_id: id,
        repository_id: Some(1),
        file_path: PathBuf::from(format!("chunk_{id}.rs")),
        language: LanguageKind::Rust,
        start_line: 1,
        end_line: 1,
        token_count: tokens.len() as u32,
        checksum: format!("chk-{id}"),
    };
    Chunk {
        id,
        language: LanguageKind::Rust,
        file_path: metadata.file_path.clone(),
        start_line: 1,
        end_line: 1,
        text: text.into(),
        identifiers: tokens.clone(),
        identifier_tokens: tokens,
        metadata,
    }
}

fn build_index(dir: &Path) {
    let builder = Bm25IndexBuilder::create(dir).unwrap();
    let mut writer = builder.writer(50_000_000).unwrap();
    writer.add_chunk(&chunk(0, "fast search engine")).unwrap();
    writer.add_chunk(&chunk(1, "search chunk one")).unwrap();
    writer.add_chunk(&chunk(2, "unrelated words here")).unwrap();
    writer.commit().unwrap();
}

fn coordinator(index: &Path, root: &Path) -> (BenchmarkCoordinator, Arc<AlertManager>) {
    let alerts = Arc::new(AlertManager::new(Arc::new(VectorTelemetry::default())));
    let coordinator = BenchmarkCoordinator::new(
        index.to_path_buf(),
        root.to_path_buf(),
        vec![BenchmarkQuery::new("q", "fast search", vec![0], 3)],
        alerts.clone(),
    )
    .unwrap();
    (coordinator, alerts)
}

#[test]
fn median_of_empty_is_zero_and_even_counts_average_the_middle() {
    assert_eq!(median_duration_ms(&[]), 0.0);
    let odd = [
        Duration::from_millis(30),
        Duration::from_millis(10),
        Duration::from_millis(20),
    ];
    assert!((median_duration_ms(&odd) - 20.0).abs() < 1e-9);
    let even = [
        Duration::from_millis(40),
        Duration::from_millis(10),
        Duration::from_millis(20),
        Duration::from_millis(30),
    ];
    assert!((median_duration_ms(&even) - 25.0).abs() < 1e-9);
}

#[test]
fn storage_appends_history_and_round_trips_baseline() {
    let dir = tempdir().unwrap();
    let storage = BenchmarkStorage::new(dir.path().join("nested/root")).unwrap();

    storage.persist(&record(BenchmarkMode::Bm25, 0.5)).unwrap();
    storage.persist(&record(BenchmarkMode::Ann, 0.6)).unwrap();
    let history: Vec<BenchmarkRecord> = storage.read_records(&storage.history_path()).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].mode, BenchmarkMode::Ann);

    assert!(storage.baseline_map().unwrap().is_empty());
    let mut results = HashMap::new();
    results.insert(BenchmarkMode::Hybrid, result(BenchmarkMode::Hybrid, 0.9));
    storage.update_baseline(&results).unwrap();
    let baseline = storage.baseline_map().unwrap();
    assert_eq!(baseline.len(), 1);
    assert_eq!(baseline[&BenchmarkMode::Hybrid].result.mrr, 0.9);
}

#[test]
fn storage_reports_invalid_data_for_corrupt_history() {
    let dir = tempdir().unwrap();
    let storage = BenchmarkStorage::new(dir.path().to_path_buf()).unwrap();
    std::fs::write(storage.history_path(), "not json").unwrap();
    let err = storage
        .persist(&record(BenchmarkMode::Bm25, 0.1))
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn storage_persists_load_tests() {
    let dir = tempdir().unwrap();
    let storage = BenchmarkStorage::new(dir.path().to_path_buf()).unwrap();
    let load = LoadTestRecord {
        timestamp: Utc::now(),
        result: LoadTestResult {
            worker_count: 2,
            duration_seconds: 5.0,
            total_queries: 10,
            actual_qps: 2.0,
            median_latency_ms: 1.0,
            max_latency_ms: 3.0,
            cpu_percent: 1.0,
            memory_usage_bytes: 1,
        },
    };
    storage.persist_load_test(&load).unwrap();
    storage.persist_load_test(&load).unwrap();
    let stored: Vec<LoadTestRecord> = storage.read_records(&storage.load_test_path()).unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].result.worker_count, 2);
}

#[test]
fn detector_flags_hybrid_and_fallback_quality_deltas() {
    let detector = RegressionDetector::default();
    let mut latest = HashMap::new();
    latest.insert(BenchmarkMode::Bm25, result(BenchmarkMode::Bm25, 0.5));
    latest.insert(BenchmarkMode::Hybrid, result(BenchmarkMode::Hybrid, 0.55));
    latest.insert(
        BenchmarkMode::Fallback,
        result(BenchmarkMode::Fallback, 0.51),
    );
    let alerts = detector.detect(&latest, &HashMap::new());
    let names: Vec<_> = alerts.iter().map(|a| a.name.as_str()).collect();
    assert!(names.contains(&"HybridQualityDelta"));
    assert!(names.contains(&"FallbackQualityDelta"));
    let hybrid = alerts
        .iter()
        .find(|a| a.name == "HybridQualityDelta")
        .unwrap();
    assert_eq!(hybrid.severity, AlertSeverity::Critical);
    assert_eq!(hybrid.threshold, 0.15);
    assert!((hybrid.value - 0.05).abs() < 1e-9);
    assert!(hybrid.message.contains("0.050"));
    let fallback = alerts
        .iter()
        .find(|a| a.name == "FallbackQualityDelta")
        .unwrap();
    assert_eq!(fallback.severity, AlertSeverity::Warning);
}

#[test]
fn detector_is_quiet_when_quality_targets_are_met() {
    let detector = RegressionDetector::default();
    let mut latest = HashMap::new();
    latest.insert(BenchmarkMode::Bm25, result(BenchmarkMode::Bm25, 0.5));
    latest.insert(BenchmarkMode::Hybrid, result(BenchmarkMode::Hybrid, 0.7));
    latest.insert(
        BenchmarkMode::Fallback,
        result(BenchmarkMode::Fallback, 0.6),
    );
    assert!(detector.detect(&latest, &HashMap::new()).is_empty());
}

#[test]
fn detector_flags_regressions_against_baseline_only_beyond_tolerance() {
    let detector = RegressionDetector::new(0.0, 0.0, 0.05);
    let mut baseline = HashMap::new();
    baseline.insert(BenchmarkMode::Bm25, record(BenchmarkMode::Bm25, 0.8));
    baseline.insert(BenchmarkMode::Ann, record(BenchmarkMode::Ann, 0.8));

    let mut latest = HashMap::new();
    latest.insert(BenchmarkMode::Bm25, result(BenchmarkMode::Bm25, 0.5));
    latest.insert(BenchmarkMode::Ann, result(BenchmarkMode::Ann, 0.78));

    let alerts = detector.detect(&latest, &baseline);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].name, "Bm25Regression");
    assert!((alerts[0].threshold - 0.85).abs() < 1e-9);
    assert_eq!(alerts[0].value, 0.5);
}

#[test]
fn run_mode_scores_the_index_and_appends_history() {
    let index = tempdir().unwrap();
    let root = tempdir().unwrap();
    build_index(index.path());
    let (coordinator, _) = coordinator(index.path(), root.path());

    let first = coordinator.run_mode(BenchmarkMode::Bm25).unwrap();
    assert_eq!(first.total_queries, 1);
    assert_eq!(first.recall_at_k, 1.0, "chunk 0 matches 'fast search'");
    assert!(first.mrr > 0.0);
    coordinator.run_mode(BenchmarkMode::Hybrid).unwrap();

    let history: Vec<BenchmarkRecord> = coordinator
        .storage
        .read_records(&coordinator.storage.history_path())
        .unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].mode, BenchmarkMode::Hybrid);
}

#[test]
fn run_mode_fails_when_index_is_missing() {
    let index = tempdir().unwrap();
    let root = tempdir().unwrap();
    let (coordinator, _) = coordinator(&index.path().join("absent"), root.path());
    assert!(coordinator.run_mode(BenchmarkMode::Bm25).is_err());
}

#[test]
fn run_suite_records_every_mode_and_updates_baseline() {
    let index = tempdir().unwrap();
    let root = tempdir().unwrap();
    build_index(index.path());
    let (coordinator, alerts) = coordinator(index.path(), root.path());

    let results = coordinator.run_suite().unwrap();
    assert_eq!(results.len(), 4);
    for mode in SUITE_MODES {
        assert_eq!(results[&mode].mode, mode);
    }
    let baseline = coordinator.storage.baseline_map().unwrap();
    assert_eq!(baseline.len(), 4);

    let again = coordinator.run_suite().unwrap();
    assert_eq!(again.len(), 4);
    let history: Vec<BenchmarkRecord> = coordinator
        .storage
        .read_records(&coordinator.storage.history_path())
        .unwrap();
    assert_eq!(history.len(), 8);
    assert!(alerts
        .current_summary()
        .iter()
        .all(|summary| summary.state == AlertState::Inactive));
}

#[tokio::test]
async fn load_test_fails_cleanly_without_an_index() {
    let index = tempdir().unwrap();
    let root = tempdir().unwrap();
    let (coordinator, _) = coordinator(&index.path().join("absent"), root.path());
    let err = coordinator
        .run_load_test(0, Duration::from_millis(1))
        .await
        .unwrap_err();
    assert!(matches!(err, BenchmarkError::Lexical(_)), "{err}");
}

#[tokio::test]
async fn load_test_reports_throughput_and_persists_the_record() {
    let index = tempdir().unwrap();
    let root = tempdir().unwrap();
    build_index(index.path());
    let (coordinator, _) = coordinator(index.path(), root.path());

    let outcome = coordinator
        .run_load_test(2, Duration::from_millis(1))
        .await
        .unwrap();
    assert_eq!(outcome.worker_count, 2);
    assert_eq!(
        outcome.duration_seconds, 5.0,
        "bursts are floored at five seconds"
    );
    assert!(outcome.total_queries > 0);
    assert!((outcome.actual_qps - outcome.total_queries as f64 / 5.0).abs() < 1e-9);
    assert!(outcome.max_latency_ms >= outcome.median_latency_ms);
    assert!(outcome.median_latency_ms > 0.0);

    let stored: Vec<LoadTestRecord> = coordinator
        .storage
        .read_records(&coordinator.storage.load_test_path())
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].result.total_queries, outcome.total_queries);
}

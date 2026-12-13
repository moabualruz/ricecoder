//! Provider evaluation scoring (runs on paused tokio time, so benchmark delays are instant).

mod common;

use std::{sync::Arc, time::Duration};

use common::{response, MockProvider};
use ricecoder_providers::{
    evaluation::{ContinuousEvaluator, ProviderEvaluator},
    performance_monitor::ProviderPerformanceMonitor,
    provider::Provider,
    ProviderError,
};

fn evaluator() -> ProviderEvaluator {
    ProviderEvaluator::new(Arc::new(ProviderPerformanceMonitor::default()))
}

#[tokio::test(start_paused = true)]
async fn perfect_provider_scores_one() {
    let p = MockProvider::new("good")
        .fallback(Ok(response(
            "Hello! 4 def fibonacci(): no, not necessarily",
        )))
        .arc();
    let dynp: Arc<dyn Provider> = p.clone();
    let ev = evaluator()
        .evaluate_provider(&dynp, "good-model")
        .await
        .unwrap();
    assert_eq!(
        (ev.provider_id.as_str(), ev.model.as_str()),
        ("good", "good-model")
    );
    assert!((ev.overall_score - 1.0).abs() < 1e-9);
    assert!((ev.reliability_score - 1.0).abs() < 1e-9);
    let names: Vec<_> = ev
        .benchmark_results
        .iter()
        .map(|b| b.benchmark_name.as_str())
        .collect();
    assert_eq!(names, ["basic_chat", "code_generation", "reasoning"]);
    let totals: Vec<_> = ev
        .benchmark_results
        .iter()
        .map(|b| (b.total_tests, b.passed_tests))
        .collect();
    assert_eq!(totals, [(2, 2), (1, 1), (1, 1)]);
    // 4 benchmark calls + 5 reliability calls
    assert_eq!(p.calls(), 9);
    // each benchmark call uses 1500 tokens and costs 2.0 (1000 in at 1.0/1k, 500 out at 2.0/1k)
    assert_eq!(ev.performance_metrics.total_tokens, 4 * 1500);
    assert!((ev.performance_metrics.total_cost - 8.0).abs() < 1e-9);
    assert!(ev.cost_efficiency_score > 0.0 && ev.cost_efficiency_score < 1.0);
    assert!(ev.performance_metrics.p95_response_time_ms >= 0.0);
}

#[tokio::test(start_paused = true)]
async fn pattern_matching_is_case_insensitive_and_partial_scores() {
    let p: Arc<dyn Provider> = MockProvider::new("half")
        .fallback(Ok(response("HELLO there")))
        .arc();
    let ev = evaluator()
        .evaluate_provider(&p, "half-model")
        .await
        .unwrap();
    let basic = &ev.benchmark_results[0];
    assert_eq!((basic.passed_tests, basic.total_tests), (1, 2));
    assert_eq!(ev.benchmark_results[1].passed_tests, 0);
    assert_eq!(ev.benchmark_results[2].passed_tests, 0);
    // weights 1.0, 1.5, 1.2 => only half of basic_chat passes
    assert!((ev.overall_score - 0.5 / 3.7).abs() < 1e-9);
}

#[tokio::test(start_paused = true)]
async fn failing_provider_gets_zero_scores_and_penalty_latency() {
    let p: Arc<dyn Provider> = MockProvider::new("bad")
        .fallback(Err(ProviderError::NetworkError("x".into())))
        .arc();
    let ev = evaluator()
        .evaluate_provider(&p, "bad-model")
        .await
        .unwrap();
    assert_eq!(ev.overall_score, 0.0);
    assert_eq!(ev.reliability_score, 0.0);
    assert!(ev
        .benchmark_results
        .iter()
        .all(|b| b.passed_tests == 0 && b.total_tokens == 0 && b.cost == 0.0));
    assert!(ev
        .benchmark_results
        .iter()
        .all(|b| (b.avg_response_time_ms - 30000.0).abs() < 1e-9));
    assert_eq!(ev.performance_metrics.total_cost, 0.0);
    assert_eq!(
        ev.cost_efficiency_score, 1.0,
        "free providers are maximally cost efficient"
    );
    assert!((ev.performance_metrics.avg_response_time_ms - 30000.0).abs() < 1e-9);
}

#[tokio::test(start_paused = true)]
async fn blank_responses_fail_every_benchmark() {
    let p: Arc<dyn Provider> = MockProvider::new("e").fallback(Ok(response("   "))).arc();
    let ev = evaluator().evaluate_provider(&p, "e-model").await.unwrap();
    assert_eq!(ev.overall_score, 0.0);
    assert_eq!(ev.reliability_score, 1.0);
}

#[tokio::test(start_paused = true)]
async fn continuous_evaluator_history_starts_empty() {
    let mut c = ContinuousEvaluator::new(Duration::from_secs(3600));
    c.add_provider("none", evaluator());
    assert!(c.get_latest_evaluation("none").await.is_none());
    assert!(c.get_evaluation_history("none").await.is_empty());
    let empty = ContinuousEvaluator::new(Duration::from_secs(1));
    empty.start_evaluation().await;
    assert!(empty.get_latest_evaluation("x").await.is_none());
}

#[test]
fn evaluation_types_roundtrip_through_json() {
    use ricecoder_providers::evaluation::PerformanceMetrics;
    let m = PerformanceMetrics {
        avg_response_time_ms: 1.5,
        p95_response_time_ms: 2.5,
        requests_per_second: 3.0,
        total_tokens: 10,
        total_cost: 0.25,
    };
    let json = serde_json::to_string(&m).unwrap();
    let back: PerformanceMetrics = serde_json::from_str(&json).unwrap();
    assert_eq!(
        (
            back.total_tokens,
            back.total_cost,
            back.p95_response_time_ms
        ),
        (10, 0.25, 2.5)
    );
}

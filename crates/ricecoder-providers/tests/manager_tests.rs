//! ProviderManager, ProviderRegistry and HealthCheckCache behavior.

mod common;

use std::{sync::Arc, time::Duration};

use common::{model, request, response, Health, MockProvider};
use futures::StreamExt;
use ricecoder_providers::{
    models::Capability,
    provider::{
        manager::{ConnectionState, ModelFilter, ModelFilterCriteria},
        Provider, ProviderManager, ProviderRegistry,
    },
    HealthCheckCache, ProviderError,
};
use serial_test::serial;

fn manager_with(providers: Vec<Arc<MockProvider>>, default: &str) -> ProviderManager {
    let mut reg = ProviderRegistry::new();
    for p in providers {
        reg.register(p).unwrap();
    }
    ProviderManager::new(reg, default.to_string())
}

// ---------- registry ----------

#[test]
fn registry_register_lookup_and_remove() {
    let mut reg = ProviderRegistry::default();
    reg.register(MockProvider::new("a").arc()).unwrap();
    reg.register(MockProvider::new("b").arc()).unwrap();
    assert_eq!(reg.provider_count(), 2);
    assert!(reg.has_provider("a") && !reg.has_provider("z"));
    assert_eq!(reg.get("a").unwrap().id(), "a");
    assert_eq!(
        reg.get_by_name("Mock Provider").unwrap().name(),
        "Mock Provider"
    );
    assert_eq!(
        reg.get("z").err().unwrap(),
        ProviderError::NotFound("z".into())
    );
    assert_eq!(
        reg.get_by_name("nope").err().unwrap(),
        ProviderError::NotFound("nope".into())
    );
    let mut ids = reg.list_provider_ids();
    ids.sort();
    assert_eq!(ids, ["a", "b"]);
    assert_eq!(reg.list_all().len(), 2);
    let mut models: Vec<_> = reg.list_all_models().into_iter().map(|m| m.id).collect();
    models.sort();
    assert_eq!(models, ["a-model", "b-model"]);
    assert_eq!(reg.list_models("a").unwrap()[0].id, "a-model");
    assert!(reg.list_models("z").is_err());
    reg.unregister("a").unwrap();
    assert_eq!(
        reg.unregister("a").unwrap_err(),
        ProviderError::NotFound("a".into())
    );
    assert_eq!(reg.provider_count(), 1);
}

// ---------- health check cache ----------

#[tokio::test]
async fn health_cache_caches_success_and_invalidates() {
    let p = MockProvider::new("h").arc();
    let dynp: Arc<dyn Provider> = p.clone();
    let cache = HealthCheckCache::default();
    assert!(cache.check_health(&dynp).await.unwrap());
    assert!(cache.check_health(&dynp).await.unwrap());
    assert_eq!(p.health_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    let cached = cache.get_cached("h").await.unwrap();
    assert!(cached.is_healthy && cached.error.is_none());
    assert!(cached.is_valid(Duration::from_secs(60)));
    assert!(!cached.is_valid(Duration::ZERO));
    cache.invalidate("h").await;
    assert!(cache.get_cached("h").await.is_none());
    cache.check_health(&dynp).await.unwrap();
    cache.invalidate_all().await;
    assert!(cache.get_cached("h").await.is_none());
}

#[tokio::test]
async fn health_cache_failure_modes() {
    let cache = HealthCheckCache::new(Duration::from_secs(60), Duration::from_secs(5));

    let unhealthy: Arc<dyn Provider> = MockProvider::new("u").health(Health::Ok(false)).arc();
    let e = cache.check_health(&unhealthy).await.unwrap_err();
    assert_eq!(e, ProviderError::ProviderError("Provider unhealthy".into()));
    // cached failure replays the same error
    assert_eq!(cache.check_health(&unhealthy).await.unwrap_err(), e);

    let failing: Arc<dyn Provider> = MockProvider::new("f")
        .health(Health::Err(ProviderError::AuthError))
        .arc();
    match cache.check_health(&failing).await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("Authentication failed")),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        cache.get_cached("f").await.unwrap().error.as_deref(),
        Some("Authentication failed")
    );

    let hung: Arc<dyn Provider> = MockProvider::new("t").health(Health::Hang).arc();
    let quick = HealthCheckCache::default()
        .with_timeout(Duration::from_millis(20))
        .with_ttl(Duration::from_secs(1));
    assert_eq!(
        quick.check_health(&hung).await.unwrap_err(),
        ProviderError::ProviderError("Health check timeout".into())
    );
}

// ---------- chat with retry ----------

#[tokio::test]
async fn chat_success_records_metrics_cost_and_analytics() {
    let p = MockProvider::new("p").arc();
    let mut m = manager_with(vec![p.clone()], "p").with_retry_count(0);
    let r = m.chat(request("p-model")).await.unwrap();
    assert_eq!(r.content, "ok");
    let metrics = m.performance_monitor().get_metrics("p").unwrap();
    assert_eq!(
        (
            metrics.total_requests,
            metrics.successful_requests,
            metrics.total_tokens
        ),
        (1, 1, 1500)
    );
    // 1000 prompt tokens at 1.0/1k + 500 completion at 2.0/1k
    assert!(
        (metrics.total_cost - 2.0).abs() < 1e-9,
        "cost {}",
        metrics.total_cost
    );
    let a = m.get_provider_analytics("p").unwrap();
    assert_eq!(
        (a.total_requests, a.successful_requests, a.total_tokens),
        (1, 1, 1500)
    );
    assert_eq!(m.get_popular_providers(5), vec![("p".to_string(), 1)]);
    assert!(m.curator().get_reliability_tracker("p").is_some());
}

#[tokio::test]
async fn chat_retries_then_succeeds() {
    let p = MockProvider::new("p")
        .scripted(vec![
            Err(ProviderError::NetworkError("down".into())),
            Ok(response("second")),
        ])
        .arc();
    let mut m = manager_with(vec![p.clone()], "p").with_retry_count(2);
    let r = m.chat(request("p-model")).await.unwrap();
    assert_eq!(r.content, "second");
    assert_eq!(p.calls(), 2);
}

#[tokio::test]
async fn chat_exhausts_retries_and_records_failure() {
    let p = MockProvider::new("p")
        .fallback(Err(ProviderError::RateLimited(5)))
        .arc();
    let mut m = manager_with(vec![p.clone()], "p").with_retry_count(1);
    assert_eq!(
        m.chat(request("p-model")).await.unwrap_err(),
        ProviderError::RateLimited(5)
    );
    assert_eq!(p.calls(), 2);
    let metrics = m.performance_monitor().get_metrics("p").unwrap();
    assert_eq!(
        (metrics.failed_requests, metrics.successful_requests),
        (1, 0)
    );
    let a = m.get_provider_analytics("p").unwrap();
    assert_eq!((a.failed_requests, a.total_tokens), (1, 0));
    assert_eq!(a.error_breakdown.get("request_failed"), Some(&1));
}

#[tokio::test]
async fn chat_timeout_maps_to_provider_error() {
    let p = MockProvider::new("slow").hanging().arc();
    let mut m = manager_with(vec![p.clone()], "slow")
        .with_retry_count(0)
        .with_timeout(Duration::from_millis(30));
    assert_eq!(
        m.chat(request("slow-model")).await.unwrap_err(),
        ProviderError::ProviderError("Request timeout".into())
    );
    assert_eq!(p.calls(), 1);
}

#[tokio::test]
async fn chat_requires_default_provider() {
    let mut m = manager_with(vec![], "missing");
    assert_eq!(
        m.chat(request("x")).await.unwrap_err(),
        ProviderError::NotFound("missing".into())
    );
    assert!(m.default_provider().is_err());
    assert!(m.chat_stream(request("x")).await.is_err());
}

#[tokio::test]
async fn chat_with_explicit_provider_and_streams() {
    let a = MockProvider::new("a")
        .fallback(Ok(response("from a")))
        .arc();
    let b = MockProvider::new("b")
        .fallback(Ok(response("from b")))
        .arc();
    let mut m = manager_with(vec![a, b], "a").with_retry_count(0);
    let pb = m.get_provider("b").unwrap();
    assert_eq!(
        m.chat_with_provider(&pb, request("b-model"))
            .await
            .unwrap()
            .content,
        "from b"
    );
    let default_stream: Vec<_> = m
        .chat_stream(request("a-model"))
        .await
        .unwrap()
        .collect()
        .await;
    assert_eq!(default_stream[0].as_ref().unwrap().content, "from a");
    let explicit: Vec<_> = m
        .chat_stream_with_provider(&pb, request("b-model"))
        .await
        .unwrap()
        .collect()
        .await;
    assert_eq!(explicit[0].as_ref().unwrap().content, "from b");
    assert_eq!(
        m.get_provider("zz").err().unwrap(),
        ProviderError::NotFound("zz".into())
    );
    assert_eq!(m.default_provider().unwrap().id(), "a");
}

// ---------- health via manager ----------

#[tokio::test]
async fn manager_health_checks_and_invalidation() {
    let ok = MockProvider::new("ok").arc();
    let bad = MockProvider::new("bad").health(Health::Ok(false)).arc();
    let m = manager_with(vec![ok.clone(), bad], "ok");
    assert!(m.health_check("ok").await.unwrap());
    assert!(m.health_check("bad").await.is_err());
    assert!(matches!(
        m.health_check("none").await,
        Err(ProviderError::NotFound(_))
    ));
    let mut all = m.health_check_all().await;
    all.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(all[0].0, "bad");
    assert!(all[0].1.is_err());
    assert!(all[1].1.as_ref().unwrap());
    assert!(m.health_check_cache().get_cached("ok").await.is_some());
    m.invalidate_health_check("ok").await;
    assert!(m.health_check_cache().get_cached("ok").await.is_none());
    m.invalidate_all_health_checks().await;
    assert!(m.health_check_cache().get_cached("bad").await.is_none());
    let custom = Arc::new(HealthCheckCache::default());
    let m2 = manager_with(vec![ok], "ok").with_health_check_cache(custom.clone());
    m2.health_check("ok").await.unwrap();
    assert!(custom.get_cached("ok").await.is_some());
}

// ---------- state, filtering, selection ----------

#[test]
fn provider_state_tracking_and_model_listing() {
    let mut m = manager_with(
        vec![MockProvider::new("a").arc(), MockProvider::new("b").arc()],
        "a",
    );
    assert!(m.get_provider_status("a").is_none());
    m.update_provider_state("a", ConnectionState::Connected, None);
    m.update_provider_state("b", ConnectionState::Error, Some("boom".into()));
    m.update_provider_state("ghost", ConnectionState::Connected, None);
    let a = m.get_provider_status("a").unwrap();
    assert_eq!(
        (a.state, a.name.as_str(), a.models.len()),
        (ConnectionState::Connected, "Mock Provider", 1)
    );
    assert!(a.last_checked.is_some() && a.error_message.is_none());
    let b = m.get_provider_status("b").unwrap();
    assert_eq!(
        (b.state, b.error_message.as_deref(), b.models.len()),
        (ConnectionState::Error, Some("boom"), 0)
    );
    let ghost = m.get_provider_status("ghost").unwrap();
    assert!(ghost.models.is_empty());
    assert_eq!(m.get_all_provider_statuses().len(), 3);

    // only connected providers contribute models
    let ids: Vec<_> = m
        .get_available_models(None)
        .into_iter()
        .map(|x| x.id)
        .collect();
    assert_eq!(ids, ["a-model"]);
    assert!(m
        .get_available_models(Some(
            ModelFilter::new().with_criterion(ModelFilterCriteria::FreeOnly)
        ))
        .is_empty());
    assert_eq!(
        m.get_available_models(Some(
            ModelFilter::default().with_criterion(ModelFilterCriteria::Provider("a".into()))
        ))
        .len(),
        1
    );
}

#[test]
fn model_filter_criteria() {
    let mut free = model("free", "x");
    free.is_free = true;
    free.pricing = None;
    free.context_window = 100;
    free.capabilities = vec![Capability::Vision];
    let paid = model("paid", "y");

    let f = |c: ModelFilterCriteria| ModelFilter::new().with_criterion(c);
    assert!(
        f(ModelFilterCriteria::FreeOnly).matches(&free)
            && !f(ModelFilterCriteria::FreeOnly).matches(&paid)
    );
    assert!(f(ModelFilterCriteria::Provider("x".into())).matches(&free));
    assert!(!f(ModelFilterCriteria::Provider("x".into())).matches(&paid));
    assert!(f(ModelFilterCriteria::Capability(Capability::Vision)).matches(&free));
    assert!(!f(ModelFilterCriteria::Capability(Capability::Vision)).matches(&paid));
    assert!(f(ModelFilterCriteria::MinContextWindow(1000)).matches(&paid));
    assert!(!f(ModelFilterCriteria::MinContextWindow(1000)).matches(&free));
    assert!(f(ModelFilterCriteria::MaxCostPerToken(0.5)).matches(&free));
    assert!(!f(ModelFilterCriteria::MaxCostPerToken(0.5)).matches(&paid));
    assert!(f(ModelFilterCriteria::MaxCostPerToken(1.5)).matches(&paid));
    let both =
        f(ModelFilterCriteria::FreeOnly).with_criterion(ModelFilterCriteria::Provider("y".into()));
    assert!(!both.matches(&free) && !both.matches(&paid));
    assert!(ModelFilter::new().matches(&paid));

    let m = manager_with(vec![], "x");
    let models = vec![free.clone(), paid.clone()];
    assert_eq!(
        m.filter_models(&models, ModelFilterCriteria::FreeOnly)
            .len(),
        1
    );
    assert_eq!(
        m.filter_models(&models, ModelFilterCriteria::Provider("y".into()))[0].id,
        "paid"
    );
    assert_eq!(
        m.filter_models(&models, ModelFilterCriteria::Capability(Capability::Code))[0].id,
        "paid"
    );
    assert_eq!(
        m.filter_models(&models, ModelFilterCriteria::MinContextWindow(500))[0].id,
        "paid"
    );
    assert_eq!(
        m.filter_models(&models, ModelFilterCriteria::MaxCostPerToken(0.5))[0].id,
        "free"
    );
}

#[test]
fn provider_selection_and_quality() {
    let mut m = manager_with(
        vec![MockProvider::new("a").arc(), MockProvider::new("b").arc()],
        "a",
    );
    assert_eq!(m.select_best_provider(None), None);
    m.update_provider_state("a", ConnectionState::Connected, None);
    m.update_provider_quality_scores();
    assert_eq!(m.select_best_provider(None), Some("a".to_string()));
    assert_eq!(
        m.select_best_provider_for_model(&[Capability::Chat], None),
        Some("a".to_string())
    );
    assert_eq!(
        m.select_best_provider_for_model(&[Capability::Vision], None),
        None
    );
    let ranked = m.get_providers_by_quality(&["a".to_string()]);
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].0, "a");
    assert!(m.curator_mut().get_quality_score("a").is_some());
    assert!(!m.should_avoid_provider("a"));
    assert_eq!(m.get_failover_provider("a"), None);
}

#[tokio::test]
async fn failing_provider_triggers_failover() {
    let bad = MockProvider::new("bad")
        .fallback(Err(ProviderError::ProviderError("x".into())))
        .arc();
    let good = MockProvider::new("good").arc();
    let mut m = manager_with(vec![bad, good], "bad").with_retry_count(0);
    m.update_provider_state("bad", ConnectionState::Connected, None);
    m.update_provider_state("good", ConnectionState::Connected, None);
    m.update_provider_quality_scores();
    for _ in 0..12 {
        m.chat(request("bad-model")).await.unwrap_err();
    }
    assert!(m.should_avoid_provider("bad"));
    assert_eq!(m.get_failover_provider("bad"), Some("good".to_string()));
    assert_eq!(m.get_failover_provider("good"), None);
}

#[test]
fn registry_accessors_and_env_autodetect() {
    let mut m = manager_with(vec![MockProvider::new("ollama").arc()], "ollama");
    assert!(m.registry().has_provider("ollama"));
    m.registry_mut()
        .register(MockProvider::new("extra").arc())
        .unwrap();
    assert_eq!(m.registry().provider_count(), 2);
    m.load_community_configs().unwrap();
    assert!(m.get_community_quality_metrics("none").is_none());
    assert!(m.get_providers_by_community_quality(3).is_empty());
    assert!(m
        .community_registry_mut()
        .get_all_approved_configs()
        .is_empty());
    assert!(m.community_registry().get_analytics("none").is_none());
}

#[tokio::test]
#[serial]
async fn auto_detect_uses_env_keys_and_registered_providers() {
    let keys = ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GOOGLE_API_KEY"];
    let saved: Vec<_> = keys.iter().map(|k| (*k, std::env::var(k).ok())).collect();
    for k in keys {
        std::env::remove_var(k);
    }
    let mut m = manager_with(
        vec![
            MockProvider::new("openai").arc(),
            MockProvider::new("ollama").arc(),
            MockProvider::new("google").arc(),
        ],
        "openai",
    );
    assert_eq!(
        m.auto_detect_providers().await.unwrap(),
        vec!["ollama".to_string()]
    );
    assert_eq!(
        m.get_provider_status("ollama").unwrap().state,
        ConnectionState::Connected
    );

    std::env::set_var("OPENAI_API_KEY", "test-key");
    std::env::set_var("GOOGLE_API_KEY", "test-key");
    std::env::set_var("ANTHROPIC_API_KEY", "test-key");
    let found = m.auto_detect_providers().await.unwrap();
    assert_eq!(found, vec!["openai", "ollama", "google"]);
    assert!(m.get_provider_status("anthropic").is_none());

    for (k, v) in saved {
        match v {
            Some(v) => std::env::set_var(k, v),
            None => std::env::remove_var(k),
        }
    }
}

// ---------- evaluation and sync wiring ----------

#[tokio::test]
async fn evaluation_requires_enabling() {
    let mut m = manager_with(vec![MockProvider::new("a").arc()], "a");
    assert_eq!(
        m.evaluate_provider("a", "a-model").await.unwrap_err(),
        ProviderError::ProviderError("Evaluation not enabled".into())
    );
    assert!(m.get_latest_evaluation("a").await.is_none());
    m.enable_evaluation();
    assert!(matches!(
        m.evaluate_provider("zz", "x").await,
        Err(ProviderError::NotFound(_))
    ));
    assert_eq!(
        m.sync_community_configs().await.unwrap_err(),
        ProviderError::ProviderError("Community sync not enabled".into())
    );
    assert!(m.get_community_sync_status().await.is_empty());
}

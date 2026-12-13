//! Community registry and database sync against a loopback endpoint.

mod common;

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

use common::model;
use mockito::Server;
use ricecoder_providers::{
    community::{CommunityQualityMetrics, ProviderSettings, RateLimitSettings},
    CommunityDatabaseConfig, CommunityDatabaseSync, CommunityProviderConfig,
    CommunityProviderRegistry, ContributionMetadata, ContributionReview, ContributionStatus,
    ContributionValidator, ProviderError, ProviderUpdate, ProviderUsage, UpdateType,
    ValidationRules,
};
use tokio::sync::RwLock;

fn metrics(score: f64) -> CommunityQualityMetrics {
    CommunityQualityMetrics {
        tester_count: 3,
        avg_quality_score: score,
        avg_reliability_score: 0.9,
        avg_cost_efficiency: 0.8,
        reported_issues: 1,
        successful_tests: 9,
        total_tests: 10,
        last_tested: SystemTime::now(),
    }
}

fn config(provider: &str, contributor: &str, quality: Option<f64>) -> CommunityProviderConfig {
    CommunityProviderConfig {
        id: String::new(),
        provider_id: provider.to_string(),
        name: format!("{provider} name"),
        description: "d".into(),
        base_url: Some("http://localhost:1".into()),
        models: vec![model(&format!("{provider}-m"), provider)],
        default_config: ProviderSettings {
            timeout: Some(Duration::from_secs(5)),
            retry_count: Some(1),
            rate_limit: Some(RateLimitSettings {
                requests_per_minute: 10,
                requests_per_hour: 100,
                burst_limit: 2,
            }),
            headers: HashMap::new(),
        },
        metadata: ContributionMetadata {
            contributor: contributor.to_string(),
            created_at: SystemTime::now(),
            updated_at: SystemTime::now(),
            version: "1.0.0".into(),
            tags: vec![],
            compatibility_notes: None,
        },
        status: ContributionStatus::Pending,
        quality_metrics: quality.map(metrics),
    }
}

fn review(
    contribution: &str,
    reviewer: &str,
    decision: ContributionStatus,
    score: Option<f64>,
) -> ContributionReview {
    ContributionReview {
        id: format!("r-{contribution}"),
        contribution_id: contribution.to_string(),
        reviewer: reviewer.to_string(),
        reviewed_at: SystemTime::now(),
        decision,
        comments: "ok".into(),
        quality_score: score,
        suggestions: vec![],
    }
}

fn body(configs: &[CommunityProviderConfig]) -> String {
    serde_json::json!({ "configurations": configs }).to_string()
}

fn sync_for(
    endpoints: Vec<String>,
    rules: ValidationRules,
    trusted: &[&str],
    auto: bool,
) -> (
    CommunityDatabaseSync,
    Arc<RwLock<CommunityProviderRegistry>>,
) {
    let registry = Arc::new(RwLock::new(CommunityProviderRegistry::new()));
    let cfg = CommunityDatabaseConfig {
        endpoints,
        sync_interval: Duration::from_secs(3600),
        trusted_sources: trusted.iter().map(|s| s.to_string()).collect(),
        auto_approve_trusted: auto,
        validation_rules: rules,
    };
    (CommunityDatabaseSync::new(cfg, registry.clone()), registry)
}

fn lax() -> ValidationRules {
    ValidationRules {
        require_pricing: false,
        require_capabilities: false,
        max_models_per_provider: 5,
        min_quality_score: 0.5,
    }
}

// ---------- registry ----------

#[test]
fn registry_review_flow_trusted_and_untrusted() {
    let mut r = CommunityProviderRegistry::new();
    let id = r
        .submit_contribution(config("p1", "alice", Some(0.9)))
        .unwrap();
    assert!(id.starts_with("contrib_p1_"));
    assert_eq!(r.get_pending_contributions()[0].id, id);
    assert_eq!(
        r.get_pending_contributions()[0].status,
        ContributionStatus::Pending
    );

    assert!(matches!(
        r.review_contribution(review("nope", "bob", ContributionStatus::Approved, Some(0.9))),
        Err(ProviderError::NotFound(m)) if m.contains("nope")
    ));

    // untrusted reviewer: review recorded but config stays pending
    r.review_contribution(review(&id, "bob", ContributionStatus::Approved, Some(0.95)))
        .unwrap();
    assert_eq!(r.get_reviews(&id).len(), 1);
    assert!(r.get_approved_config("p1").is_none());
    assert!(!r.is_trusted_contributor("bob"));

    // trusted reviewer with low score: still pending
    r.add_trusted_contributor("bob".into());
    assert!(r.is_trusted_contributor("bob"));
    r.review_contribution(review(&id, "bob", ContributionStatus::Approved, Some(0.5)))
        .unwrap();
    assert!(r.get_approved_config("p1").is_none());

    // trusted reviewer, rejection: still pending
    r.review_contribution(review(&id, "bob", ContributionStatus::Rejected, Some(0.99)))
        .unwrap();
    assert!(r.get_approved_config("p1").is_none());

    // trusted + approved + score >= 0.8
    r.review_contribution(review(&id, "bob", ContributionStatus::Approved, Some(0.85)))
        .unwrap();
    let approved = r.get_approved_config("p1").unwrap();
    assert_eq!(approved.status, ContributionStatus::Approved);
    assert!(r.get_pending_contributions().is_empty());
    assert_eq!(r.get_all_approved_configs().len(), 1);
    assert_eq!(r.get_reviews(&id).len(), 4);
    assert!(r.get_reviews("other").is_empty());
    // approved configs can still receive reviews
    r.review_contribution(review(&id, "carol", ContributionStatus::Deprecated, None))
        .unwrap();
    assert_eq!(r.get_reviews(&id).len(), 5);
}

#[test]
fn registry_updates_analytics_and_quality() {
    let mut r = CommunityProviderRegistry::new();
    let upd = |id: &str, ty: UpdateType| ProviderUpdate {
        id: id.into(),
        provider_id: "p".into(),
        update_type: ty,
        description: "x".into(),
        breaking_changes: false,
        required_actions: vec![],
        updated_at: SystemTime::now(),
        version: "1".into(),
    };
    r.add_update(upd("u1", UpdateType::NewModel));
    r.add_update(upd("u2", UpdateType::SecurityUpdate));
    assert_eq!(r.get_updates("p").len(), 2);
    assert_eq!(
        r.get_updates("p")[1].update_type,
        UpdateType::SecurityUpdate
    );
    assert!(r.get_updates("zz").is_empty());

    let usage = |ok: bool, tokens: u64, ms: u64, err: Option<&str>| ProviderUsage {
        success: ok,
        tokens_used: tokens,
        cost: 0.5,
        response_time_ms: ms,
        model: "m".into(),
        error_type: err.map(str::to_string),
    };
    r.record_usage("p", usage(true, 100, 100, None));
    r.record_usage("p", usage(false, 0, 300, Some("timeout")));
    r.record_usage("p", usage(false, 0, 200, None));
    r.record_usage("q", usage(true, 5, 10, None));
    let a = r.get_analytics("p").unwrap();
    assert_eq!(
        (a.total_requests, a.successful_requests, a.failed_requests),
        (3, 1, 2)
    );
    assert!((a.avg_response_time_ms - 200.0).abs() < 1e-9);
    assert_eq!(a.error_breakdown.get("timeout"), Some(&1));
    assert_eq!(a.error_breakdown.get("unknown"), Some(&1));
    assert_eq!(a.popular_models.get("m"), Some(&3));
    assert_eq!(r.get_all_analytics().len(), 2);
    assert_eq!(r.get_popular_providers(1), vec![("p".to_string(), 3)]);
    assert_eq!(r.get_popular_providers(10).len(), 2);

    // quality metrics need an approved config plus analytics
    assert!(r.get_community_quality_metrics("p").is_none());
    r.add_trusted_contributor("rev".into());
    let id = r.submit_contribution(config("p", "alice", None)).unwrap();
    r.review_contribution(review(&id, "rev", ContributionStatus::Approved, Some(0.9)))
        .unwrap();
    let derived = r.get_community_quality_metrics("p").unwrap();
    assert_eq!(
        (
            derived.total_tests,
            derived.successful_tests,
            derived.reported_issues
        ),
        (3, 1, 2)
    );
    assert!((derived.avg_reliability_score - 1.0 / 3.0).abs() < 1e-9);
    assert!((derived.avg_quality_score - 0.8 / 3.0).abs() < 1e-9);
    assert!((derived.avg_cost_efficiency - 1.0 / (1.0 + 1.5 / 3.0)).abs() < 1e-9);

    let id2 = r
        .submit_contribution(config("q", "alice", Some(0.77)))
        .unwrap();
    r.review_contribution(review(&id2, "rev", ContributionStatus::Approved, Some(0.9)))
        .unwrap();
    assert_eq!(
        r.get_community_quality_metrics("q")
            .unwrap()
            .avg_quality_score,
        0.77
    );
    assert_eq!(
        r.get_providers_by_community_quality(5),
        vec![("q".to_string(), 0.77)]
    );
    assert!(r.get_providers_by_community_quality(0).is_empty());
}

// ---------- validator ----------

#[test]
fn contribution_validator_rules() {
    let rules = ValidationRules {
        require_pricing: true,
        require_capabilities: true,
        max_models_per_provider: 2,
        min_quality_score: 0.6,
    };
    let v = ContributionValidator::new(rules);
    let err = |c: &CommunityProviderConfig| match v.validate(c).unwrap_err() {
        ProviderError::ConfigError(m) => m,
        e => panic!("{e:?}"),
    };
    v.validate(&config("p", "a", Some(0.7))).unwrap();
    v.validate(&config("p", "a", None)).unwrap();

    let mut c = config("p", "a", None);
    c.provider_id.clear();
    assert!(err(&c).contains("Provider ID"));
    let mut c = config("p", "a", None);
    c.name.clear();
    assert!(err(&c).contains("name"));
    let mut c = config("p", "a", None);
    c.models.clear();
    assert!(err(&c).contains("At least one model"));
    let mut c = config("p", "a", None);
    c.models[0].pricing = None;
    assert!(err(&c).contains("Pricing"));
    let mut c = config("p", "a", None);
    c.models[0].capabilities.clear();
    assert!(err(&c).contains("Capabilities are required for model p-m"));
    let mut c = config("p", "a", None);
    c.models = (0..3).map(|i| model(&format!("m{i}"), "p")).collect();
    assert!(err(&c).contains("Too many models: 3 (max 2)"));
    assert!(err(&config("p", "a", Some(0.1))).contains("Quality score too low"));

    let d = ValidationRules::default();
    assert!(d.require_pricing && d.require_capabilities);
    assert_eq!((d.max_models_per_provider, d.min_quality_score), (20, 0.6));
    let c = CommunityDatabaseConfig::default();
    assert_eq!(c.endpoints.len(), 2);
    assert!(c.auto_approve_trusted);
    assert!(c.trusted_sources.contains(&"ricecoder-team".to_string()));
    assert_eq!(c.sync_interval, Duration::from_secs(3600));
}

// ---------- sync ----------

#[tokio::test]
async fn sync_now_submits_valid_configs_and_skips_invalid() {
    let mut server = Server::new_async().await;
    let mut bad_name = config("bad", "carl", None);
    bad_name.name.clear();
    let mut too_many = config("many", "carl", None);
    too_many.models = (0..6).map(|i| model(&format!("m{i}"), "many")).collect();
    let low = config("low", "carl", Some(0.1));
    let m = server
        .mock("GET", "/db")
        .match_header("user-agent", "RiceCoder-CommunitySync/1.0")
        .with_body(body(&[
            config("good1", "carl", None),
            config("good2", "carl", Some(0.9)),
            bad_name,
            too_many,
            low,
        ]))
        .create_async()
        .await;
    let (sync, registry) = sync_for(vec![format!("{}/db", server.url())], lax(), &[], false);
    assert_eq!(sync.sync_now().await.unwrap(), 2);
    m.assert_async().await;
    let reg = registry.read().await;
    let mut pending: Vec<_> = reg
        .get_pending_contributions()
        .into_iter()
        .map(|c| c.provider_id.clone())
        .collect();
    pending.sort();
    assert_eq!(pending, ["good1", "good2"]);
    assert!(reg.get_all_approved_configs().is_empty());
}

#[tokio::test]
async fn sync_enforces_pricing_and_capability_rules() {
    let mut server = Server::new_async().await;
    let mut no_price = config("noprice", "c", None);
    no_price.models[0].pricing = None;
    let mut no_caps = config("nocaps", "c", None);
    no_caps.models[0].capabilities.clear();
    server
        .mock("GET", "/db")
        .with_body(body(&[no_price, no_caps, config("fine", "c", None)]))
        .create_async()
        .await;
    let rules = ValidationRules {
        require_pricing: true,
        require_capabilities: true,
        max_models_per_provider: 5,
        min_quality_score: 0.0,
    };
    let (sync, registry) = sync_for(vec![format!("{}/db", server.url())], rules, &[], false);
    assert_eq!(sync.sync_now().await.unwrap(), 1);
    assert_eq!(
        registry.read().await.get_pending_contributions()[0].provider_id,
        "fine"
    );
}

#[tokio::test]
async fn sync_errors_are_mapped() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/500")
        .with_status(500)
        .create_async()
        .await;
    server
        .mock("GET", "/junk")
        .with_body("not json")
        .create_async()
        .await;
    let (sync, _) = sync_for(vec![format!("{}/500", server.url())], lax(), &[], false);
    assert!(
        matches!(sync.sync_now().await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("HTTP error") && m.contains("500"))
    );
    let (sync, _) = sync_for(vec![format!("{}/junk", server.url())], lax(), &[], false);
    assert!(
        matches!(sync.sync_now().await.unwrap_err(), ProviderError::ParseError(m) if m.contains("Failed to parse"))
    );
    let (sync, _) = sync_for(vec!["http://127.0.0.1:1/db".into()], lax(), &[], false);
    assert!(
        matches!(sync.sync_now().await.unwrap_err(), ProviderError::NetworkError(m) if m.contains("Failed to fetch"))
    );
    let (sync, _) = sync_for(vec![], lax(), &[], false);
    assert_eq!(sync.sync_now().await.unwrap(), 0);
}

#[tokio::test]
async fn export_and_import_roundtrip() {
    let (sync, registry) = sync_for(vec![], lax(), &[], false);
    assert!(sync.export_approved_configs().await.is_empty());
    assert_eq!(
        sync.import_configs(vec![config("a", "x", None), config("b", "x", None)])
            .await
            .unwrap(),
        2
    );
    assert_eq!(registry.read().await.get_pending_contributions().len(), 2);
    assert!(sync.get_sync_status().await.is_empty());
    assert!(sync.get_endpoint_status("none").await.is_none());
}

#[tokio::test]
async fn start_sync_records_status_per_endpoint() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/ok")
        .with_body(body(&[config("g", "c", None)]))
        .create_async()
        .await;
    server
        .mock("GET", "/bad")
        .with_status(503)
        .create_async()
        .await;
    let ok = format!("{}/ok", server.url());
    let bad = format!("{}/bad", server.url());
    let (sync, _) = sync_for(vec![ok.clone(), bad.clone()], lax(), &[], false);
    sync.start_sync().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if sync.get_sync_status().await.len() == 2 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "sync status never populated"
        );
        tokio::task::yield_now().await;
    }
    let s_ok = sync.get_endpoint_status(&ok).await.unwrap();
    assert!(
        s_ok.success
            && s_ok.configs_synced == 1
            && s_ok.error_message.is_none()
            && s_ok.last_sync.is_some()
    );
    let s_bad = sync.get_endpoint_status(&bad).await.unwrap();
    assert!(!s_bad.success && s_bad.configs_synced == 0);
    assert!(s_bad.error_message.unwrap().contains("503"));
}

#[tokio::test]
async fn sync_auto_approves_trusted_sources() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/db")
        .with_body(body(&[
            config("trusted", "ricecoder-team", Some(0.95)),
            config("stranger", "someone", Some(0.95)),
        ]))
        .create_async()
        .await;
    let (sync, registry) = sync_for(
        vec![format!("{}/db", server.url())],
        lax(),
        &["ricecoder-team"],
        true,
    );
    assert_eq!(sync.sync_now().await.unwrap(), 2);
    let reg = registry.read().await;
    let approved = reg
        .get_approved_config("trusted")
        .expect("trusted contribution should be auto-approved");
    assert_eq!(approved.status, ContributionStatus::Approved);
    assert!(reg.get_approved_config("stranger").is_none());
    assert_eq!(reg.get_pending_contributions().len(), 1);
    let reviews = reg.get_reviews(&approved.id);
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].reviewer, "community-sync");
}

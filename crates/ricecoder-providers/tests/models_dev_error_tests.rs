//! models.dev fetcher (loopback + temp cache), model registry lookups and error conversions.

mod common;

use std::{
    net::TcpListener,
    time::{Duration, SystemTime},
};

use common::model;
use mockito::Server;
use ricecoder_providers::{
    global_registry,
    models::Capability,
    models_dev::{ModelsDevCache, ModelsDevModel, ModelsDevResponse, ModelsFetcher},
    ModelRegistry, ProviderError,
};
use serde_json::json;

fn fetcher(dir: &tempfile::TempDir) -> ModelsFetcher {
    ModelsFetcher::with_cache_path(dir.path().join("models.json")).unwrap()
}

fn api_body() -> String {
    json!({"models": [
        {"id": "a", "name": "Model A", "provider": "p1", "context_window": 1000, "capabilities": ["chat", "vision", "bogus"]},
        {"id": "b", "name": "Model B", "provider": "p2", "context_window": 2000, "capabilities": ["function_calling", "streaming", "code"], "status": "beta", "experimental": true}
    ]}).to_string()
}

// ---------- fetch ----------

#[tokio::test]
async fn fetch_converts_models_and_sends_user_agent() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/api.json")
        .match_header("user-agent", "ricecoder/0.1")
        .with_body(api_body())
        .create_async()
        .await;
    let dir = tempfile::tempdir().unwrap();
    let f = fetcher(&dir).with_api_url(format!("{}/api.json", server.url()));
    let models = f.fetch().await.unwrap();
    m.assert_async().await;
    assert_eq!(models.len(), 2);
    assert_eq!(
        (
            models[0].id.as_str(),
            models[0].provider.as_str(),
            models[0].context_window
        ),
        ("a", "p1", 1000)
    );
    assert_eq!(
        models[0].capabilities,
        [Capability::Chat, Capability::Vision]
    );
    assert_eq!(
        models[1].capabilities,
        [
            Capability::FunctionCalling,
            Capability::Streaming,
            Capability::Code
        ]
    );
    assert!(models.iter().all(|m| m.pricing.is_none() && !m.is_free));
}

#[tokio::test]
async fn fetch_errors_map_to_network_and_serialization() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/bad")
        .with_body("[]")
        .create_async()
        .await;
    let f = fetcher(&dir).with_api_url(format!("{}/bad", server.url()));
    assert!(matches!(
        f.fetch().await.unwrap_err(),
        ProviderError::SerializationError(_)
    ));

    let dead = fetcher(&dir).with_api_url("http://127.0.0.1:1/api.json");
    assert!(matches!(
        dead.fetch().await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
}

#[tokio::test]
async fn fetch_with_cache_writes_then_serves_from_cache() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/api.json")
        .with_body(api_body())
        .expect(1)
        .create_async()
        .await;
    let dir = tempfile::tempdir().unwrap();
    let f = fetcher(&dir).with_api_url(format!("{}/api.json", server.url()));
    assert!(f.get_cached().is_none());
    assert_eq!(f.fetch_with_cache().await.unwrap().len(), 2);
    assert_eq!(f.fetch_with_cache().await.unwrap().len(), 2);
    assert_eq!(f.get_cached().unwrap().len(), 2);
    m.assert_async().await;
}

#[tokio::test]
async fn fetch_with_cache_survives_unwritable_cache() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/api.json")
        .with_body(api_body())
        .create_async()
        .await;
    let dir = tempfile::tempdir().unwrap();
    let f = ModelsFetcher::with_cache_path(dir.path().join("missing-dir/models.json"))
        .unwrap()
        .with_api_url(format!("{}/api.json", server.url()));
    assert_eq!(f.fetch_with_cache().await.unwrap().len(), 2);
}

// ---------- cache file ----------

#[test]
fn cache_roundtrip_expiry_and_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let f = fetcher(&dir);
    assert!(f.get_cached().is_none(), "missing file");

    f.save_cache(&[model("x", "p")]).unwrap();
    let got = f.get_cached().unwrap();
    assert_eq!((got.len(), got[0].id.as_str()), (1, "x"));

    let stale = ModelsDevCache {
        models: vec![model("old", "p")],
        fetched_at: SystemTime::now() - Duration::from_secs(25 * 3600),
    };
    std::fs::write(
        dir.path().join("models.json"),
        serde_json::to_string(&stale).unwrap(),
    )
    .unwrap();
    assert!(f.get_cached().is_none(), "expired");

    std::fs::write(dir.path().join("models.json"), "{ not json").unwrap();
    assert!(f.get_cached().is_none(), "corrupt");

    // a directory where the cache file should be is unreadable
    let blocked = ModelsFetcher::with_cache_path(dir.path().to_path_buf()).unwrap();
    assert!(blocked.get_cached().is_none());
    assert!(
        matches!(blocked.save_cache(&[]).unwrap_err(), ProviderError::ConfigError(m) if m.contains("write cache"))
    );
}

#[test]
fn merge_prefers_local_and_keeps_both_sides() {
    let mut api_a = model("shared", "api");
    api_a.name = "API".into();
    let mut local = model("shared", "local");
    local.name = "LOCAL".into();
    let merged = ModelsFetcher::merge_models(
        vec![api_a, model("api-only", "api")],
        vec![local, model("local-only", "local")],
    );
    assert_eq!(merged.len(), 3);
    assert_eq!(
        merged.iter().find(|m| m.id == "shared").unwrap().name,
        "LOCAL"
    );
    assert!(
        merged.iter().any(|m| m.id == "api-only") && merged.iter().any(|m| m.id == "local-only")
    );
}

#[test]
fn response_types_deserialize_with_defaults() {
    let r: ModelsDevResponse = serde_json::from_str(&api_body()).unwrap();
    assert_eq!(
        (r.models[0].status.as_str(), r.models[0].experimental),
        ("", false)
    );
    assert_eq!(
        (r.models[1].status.as_str(), r.models[1].experimental),
        ("beta", true)
    );
    let m: ModelsDevModel = serde_json::from_value(
        json!({"id":"i","name":"n","provider":"p","context_window":1,"capabilities":[]}),
    )
    .unwrap();
    assert!(m.capabilities.is_empty());
}

// ---------- registry (sync: models-api fetch is skipped without a runtime) ----------

#[test]
fn registry_unknown_lookups_are_empty() {
    let r = ModelRegistry::with_cache_ttl(Duration::from_secs(3600));
    assert!(r.get_provider_models("no-such-provider-xyz").is_empty());
    assert!(r.find_model("no-such-model-xyz").is_none());
    let all = r.get_all_models();
    assert!(all.iter().all(|m| !m.id.is_empty()));
    let _ = ModelRegistry::default().force_refresh();
    assert!(global_registry().find_model("no-such-model-xyz").is_none());
}

// ---------- error conversions ----------

#[test]
fn serde_error_converts_to_serialization_error() {
    let e: ProviderError = serde_json::from_str::<u32>("x").unwrap_err().into();
    assert!(matches!(e, ProviderError::SerializationError(m) if !m.is_empty()));
}

#[tokio::test]
async fn reqwest_errors_map_by_kind() {
    let connect = reqwest::get("http://127.0.0.1:1/").await.unwrap_err();
    assert!(matches!(
        ProviderError::from(connect),
        ProviderError::NetworkError(_)
    ));

    // accepts TCP connections in the backlog but never answers
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", silent.local_addr().unwrap());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();
    let timeout = client.get(url).send().await.unwrap_err();
    assert_eq!(
        ProviderError::from(timeout),
        ProviderError::ProviderError("Request timeout".into())
    );

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/")
        .with_body("not json")
        .create_async()
        .await;
    let decode = reqwest::get(server.url())
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap_err();
    assert!(
        matches!(ProviderError::from(decode), ProviderError::ProviderError(m) if m != "Request timeout")
    );
}

#[test]
fn error_display_messages() {
    assert_eq!(
        ProviderError::AuthError.to_string(),
        "Authentication failed"
    );
    assert_eq!(
        ProviderError::RateLimited(7).to_string(),
        "Rate limited, retry after 7 seconds"
    );
    assert_eq!(
        ProviderError::ContextTooLarge(10, 5).to_string(),
        "Context too large: 10 tokens, max 5"
    );
    assert_eq!(
        ProviderError::NotFound("x".into()).to_string(),
        "Provider not found: x"
    );
    assert_eq!(
        ProviderError::ModelNotAvailable("m".into()).to_string(),
        "Model not available: m"
    );
    assert_eq!(
        ProviderError::Internal("i".into()).to_string(),
        "Internal error: i"
    );
}

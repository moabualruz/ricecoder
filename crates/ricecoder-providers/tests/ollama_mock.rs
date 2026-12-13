//! Ollama provider and config tests against a loopback mock server.

use std::{net::TcpListener, path::PathBuf};

use futures::StreamExt;
use mockito::{Matcher, Server};
use ricecoder_providers::{
    models::{ChatRequest, FinishReason, Message},
    provider::Provider,
    providers::OllamaConfig,
    OllamaProvider, ProviderError,
};
use serial_test::serial;

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![Message {
            role: "user".to_string(),
            content: "hi".to_string(),
        }],
        temperature: None,
        max_tokens: None,
        stream: false,
    }
}

fn dead_url() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    format!("http://127.0.0.1:{port}")
}

const ENV_KEYS: [&str; 4] = [
    "OLLAMA_BASE_URL",
    "OLLAMA_DEFAULT_MODEL",
    "OLLAMA_TIMEOUT_SECS",
    "OLLAMA_CACHE_TTL_SECS",
];

fn clear_env() {
    for k in ENV_KEYS {
        std::env::remove_var(k);
    }
}

// ---------- provider ----------

#[test]
fn constructors_and_static_info() {
    assert!(matches!(
        OllamaProvider::new(String::new()),
        Err(ProviderError::ConfigError(_))
    ));
    let p = OllamaProvider::with_default_endpoint().unwrap();
    assert_eq!(p.id(), "ollama");
    assert_eq!(p.name(), "Ollama");
    let ids: Vec<_> = p.models().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["mistral", "neural-chat", "llama2"]);
    assert_eq!(p.count_tokens("12345678", "any").unwrap(), 2);
    assert_eq!(p.count_tokens("123456789", "any").unwrap(), 3);
}

#[tokio::test]
async fn fetch_models_populates_and_caches() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/api/tags")
        .with_body(r#"{"models":[{"name":"codellama"},{"name":"phi"}]}"#)
        .expect(1)
        .create_async()
        .await;
    let mut p = OllamaProvider::new(server.url()).unwrap();
    p.fetch_models().await.unwrap();
    let models = p.models();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].id, "codellama");
    assert!(models[0].is_free && models[0].pricing.is_none());
    assert_eq!(models[0].provider, "ollama");

    // cached: no second request
    p.fetch_models().await.unwrap();
    assert_eq!(p.get_models_with_fallback().await.len(), 2);
    m.assert_async().await;
}

#[tokio::test]
async fn fetch_models_error_paths() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/api/tags")
        .with_status(500)
        .create_async()
        .await;
    let mut p = OllamaProvider::new(server.url()).unwrap();
    match p.fetch_models().await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("500")),
        e => panic!("{e:?}"),
    }
    // nothing cached: fallback defaults
    let fb = p.get_models_with_fallback().await;
    assert_eq!(fb.len(), 3);

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/api/tags")
        .with_body("not json")
        .create_async()
        .await;
    let mut p = OllamaProvider::new(server.url()).unwrap();
    match p.fetch_models().await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("Failed to parse")),
        e => panic!("{e:?}"),
    }

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/api/tags")
        .with_body("{}")
        .create_async()
        .await;
    let mut p = OllamaProvider::new(server.url()).unwrap();
    p.fetch_models().await.unwrap();
    assert!(p.models().len() == 3, "empty list falls back to defaults");
}

#[tokio::test]
async fn chat_sends_expected_body_and_maps_done() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/api/chat")
        .match_body(Matcher::PartialJson(serde_json::json!({
            "model": "mistral",
            "stream": false,
            "messages": [{"role": "user", "content": "hi"}]
        })))
        .with_body(r#"{"message":{"role":"assistant","content":"yo"},"done":true}"#)
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    let r = p.chat(request("mistral")).await.unwrap();
    assert_eq!(r.content, "yo");
    assert_eq!(r.model, "mistral");
    assert_eq!(r.finish_reason, FinishReason::Stop);
    assert_eq!(r.usage.total_tokens, 0);
    m.assert_async().await;

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/api/chat")
        .with_body(r#"{"message":{"role":"assistant","content":"partial"},"done":false}"#)
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    assert_eq!(
        p.chat(request("mistral")).await.unwrap().finish_reason,
        FinishReason::Error
    );
}

#[tokio::test]
async fn chat_error_mapping() {
    let mut server = Server::new_async().await;
    server
        .mock("POST", "/api/chat")
        .with_status(404)
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    match p.chat(request("x")).await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("404")),
        e => panic!("{e:?}"),
    }

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/api/chat")
        .with_body("garbage")
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    match p.chat(request("x")).await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("Failed to parse")),
        e => panic!("{e:?}"),
    }

    let p = OllamaProvider::new(dead_url()).unwrap();
    assert!(matches!(
        p.chat(request("x")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
    assert!(matches!(
        p.chat_stream(request("x")).await.err().unwrap(),
        ProviderError::NetworkError(_)
    ));
    assert!(matches!(
        p.health_check().await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
    assert!(!p.detect_availability().await);
}

#[tokio::test]
async fn chat_stream_parses_ndjson() {
    let mut server = Server::new_async().await;
    let body = "{\"message\":{\"role\":\"assistant\",\"content\":\"a\"},\"done\":false}\n\n{\"message\":{\"role\":\"assistant\",\"content\":\"b\"},\"done\":true}\nnot-json\n";
    let m = server
        .mock("POST", "/api/chat")
        .match_body(Matcher::PartialJson(serde_json::json!({"stream": true})))
        .with_body(body)
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    let items: Vec<_> = p
        .chat_stream(request("llama2"))
        .await
        .unwrap()
        .collect()
        .await;
    assert_eq!(items.len(), 3);
    let first = items[0].as_ref().unwrap();
    assert_eq!(
        (first.content.as_str(), first.finish_reason),
        ("a", FinishReason::Error)
    );
    let second = items[1].as_ref().unwrap();
    assert_eq!(
        (second.content.as_str(), second.finish_reason),
        ("b", FinishReason::Stop)
    );
    assert!(matches!(items[2], Err(ProviderError::ParseError(_))));
    m.assert_async().await;

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/api/chat")
        .with_status(503)
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    assert!(matches!(
        p.chat_stream(request("x")).await.err().unwrap(),
        ProviderError::ProviderError(_)
    ));
}

#[tokio::test]
async fn health_check_and_detect_availability() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/api/tags")
        .with_body("{}")
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    assert!(p.health_check().await.unwrap());
    assert!(p.detect_availability().await);

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/api/tags")
        .with_status(500)
        .create_async()
        .await;
    let p = OllamaProvider::new(server.url()).unwrap();
    assert!(!p.health_check().await.unwrap());
    assert!(!p.detect_availability().await);
}

// ---------- config ----------

#[test]
fn config_defaults_and_durations() {
    let c = OllamaConfig::default();
    assert_eq!(c.base_url, "http://localhost:11434");
    assert_eq!(c.default_model, "mistral");
    assert_eq!(c.timeout().as_secs(), 30);
    assert_eq!(c.cache_ttl().as_secs(), 300);
    c.validate().unwrap();
}

#[test]
fn config_validation_failures() {
    let bad = |f: fn(&mut OllamaConfig)| {
        let mut c = OllamaConfig::default();
        f(&mut c);
        match c.validate().unwrap_err() {
            ProviderError::ConfigError(m) => m,
            e => panic!("{e:?}"),
        }
    };
    assert!(bad(|c| c.base_url.clear()).contains("cannot be empty"));
    assert!(bad(|c| c.base_url = "ftp://x".into()).contains("http://"));
    assert!(bad(|c| c.default_model.clear()).contains("model"));
    assert!(bad(|c| c.timeout_secs = 0).contains("timeout"));
    assert!(bad(|c| c.cache_ttl_secs = 0).contains("TTL"));
}

#[test]
fn config_file_merge_and_load() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("config.yaml");
    std::fs::write(
        &path,
        "ollama:\n  base_url: http://example.test:1\n  timeout_secs: 7\n",
    )
    .unwrap();
    let mut c = OllamaConfig::default();
    c.merge_from_file(&path).unwrap();
    assert_eq!(c.base_url, "http://example.test:1");
    assert_eq!(c.timeout_secs, 7);
    assert_eq!(c.default_model, "mistral");

    std::fs::write(
        &path,
        "ollama:\n  default_model: phi\n  cache_ttl_secs: 9\n",
    )
    .unwrap();
    let mut c2 = OllamaConfig::default();
    c2.load_from_file(&path).unwrap();
    assert_eq!((c2.default_model.as_str(), c2.cache_ttl_secs), ("phi", 9));

    // no ollama section: unchanged
    std::fs::write(&path, "other: 1\n").unwrap();
    let mut c3 = OllamaConfig::default();
    c3.merge_from_file(&path).unwrap();
    assert_eq!(c3.base_url, OllamaConfig::default().base_url);

    // missing file is skipped
    let missing = dir.path().join("none.yaml");
    c3.merge_from_file(&missing).unwrap();
    c3.load_from_file(&missing).unwrap();

    // bad yaml
    std::fs::write(&path, "ollama: [unclosed").unwrap();
    assert!(matches!(
        c3.merge_from_file(&path).unwrap_err(),
        ProviderError::ConfigError(m) if m.contains("parse")
    ));
    assert!(matches!(
        c3.load_from_file(&path).unwrap_err(),
        ProviderError::ConfigError(_)
    ));
}

#[test]
#[serial]
fn config_env_overrides() {
    clear_env();
    std::env::set_var("OLLAMA_BASE_URL", "http://env.test:2");
    std::env::set_var("OLLAMA_DEFAULT_MODEL", "envmodel");
    std::env::set_var("OLLAMA_TIMEOUT_SECS", "11");
    std::env::set_var("OLLAMA_CACHE_TTL_SECS", "12");
    let mut c = OllamaConfig::default();
    c.load_from_env();
    assert_eq!(c.base_url, "http://env.test:2");
    assert_eq!(c.default_model, "envmodel");
    assert_eq!((c.timeout_secs, c.cache_ttl_secs), (11, 12));

    std::env::set_var("OLLAMA_TIMEOUT_SECS", "abc");
    std::env::set_var("OLLAMA_CACHE_TTL_SECS", "-1");
    let mut c = OllamaConfig::default();
    c.load_from_env();
    assert_eq!((c.timeout_secs, c.cache_ttl_secs), (30, 300));
    clear_env();
}

#[test]
#[serial]
fn config_precedence_global_then_env() {
    clear_env();
    let home = tempfile::tempdir().unwrap();
    let old_home = std::env::var("HOME").ok();
    std::fs::create_dir_all(home.path().join(".ricecoder")).unwrap();
    std::fs::write(
        home.path().join(".ricecoder/config.yaml"),
        "ollama:\n  base_url: http://global.test:3\n  default_model: gm\n",
    )
    .unwrap();
    std::env::set_var("HOME", home.path());
    assert_eq!(
        OllamaConfig::get_global_config_path(),
        home.path().join(".ricecoder/config.yaml")
    );
    assert_eq!(
        OllamaConfig::get_project_config_path(),
        PathBuf::from(".ricecoder/config.yaml")
    );

    let c = OllamaConfig::load_with_precedence().unwrap();
    assert_eq!(c.base_url, "http://global.test:3");
    assert_eq!(c.default_model, "gm");

    std::env::set_var("OLLAMA_DEFAULT_MODEL", "envwins");
    let p = OllamaProvider::from_config().unwrap();
    assert_eq!(p.config().unwrap().default_model, "envwins");

    std::env::set_var("OLLAMA_TIMEOUT_SECS", "0");
    assert!(OllamaConfig::load_with_precedence().is_err());

    clear_env();
    match old_home {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
}

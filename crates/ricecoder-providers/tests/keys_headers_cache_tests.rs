//! ApiKeyManager, security headers and ProviderCache behavior.

mod common;

use std::collections::HashMap;

use common::{request, response};
use ricecoder_providers::{
    models::ApiKeyConfig, ApiKeyManager, ProviderCache, ProviderError, SecurityHeadersBuilder,
    SecurityHeadersValidator,
};
use serial_test::serial;

fn key_cfg(var: &str) -> ApiKeyConfig {
    ApiKeyConfig {
        env_var: var.to_string(),
        secure_storage: false,
    }
}

// ---------- api keys ----------

#[test]
#[serial]
fn key_lookup_prefers_store_then_env() {
    let var = "RICECODER_TEST_ONLY_KEY_A";
    std::env::remove_var(var);
    let mut m = ApiKeyManager::default();
    m.register_config("p".into(), key_cfg(var));
    assert_eq!(m.configured_providers(), ["p"]);
    assert!(!m.has_key("p"));
    assert_eq!(
        m.get_key("p").unwrap_err(),
        ProviderError::ConfigError("API key not found for provider 'p'".into())
    );

    std::env::set_var(var, "env-value");
    assert!(m.has_key("p"));
    assert_eq!(m.get_key("p").unwrap(), "env-value");
    assert_eq!(m.cached_key_count(), 0);

    m.store_key("p".into(), "stored".into());
    assert_eq!(m.get_key("p").unwrap(), "stored");
    assert_eq!(m.cached_key_count(), 1);
    std::env::remove_var(var);
    assert!(m.has_key("p"), "stored key survives env removal");
}

#[test]
#[serial]
fn load_from_env_caches_present_variables_only() {
    let (a, b) = ("RICECODER_TEST_ONLY_KEY_B", "RICECODER_TEST_ONLY_KEY_C");
    std::env::set_var(a, "va");
    std::env::remove_var(b);
    let mut m = ApiKeyManager::new();
    m.register_config("a".into(), key_cfg(a));
    m.register_config("b".into(), key_cfg(b));
    m.load_from_env().unwrap();
    assert_eq!(m.cached_key_count(), 1);
    std::env::remove_var(a);
    assert_eq!(m.get_key("a").unwrap(), "va");
    assert!(m.get_key("b").is_err());
    assert!(!m.has_key("nobody"));
}

#[test]
fn rotate_and_clear_keys() {
    let mut m = ApiKeyManager::new();
    assert_eq!(
        m.rotate_key("p".into(), String::new()).unwrap_err(),
        ProviderError::ConfigError("API key cannot be empty".into())
    );
    m.rotate_key("p".into(), "k1".into()).unwrap();
    m.rotate_key("p".into(), "k2".into()).unwrap();
    m.store_key("q".into(), "k3".into());
    assert_eq!(m.get_key("p").unwrap(), "k2");
    m.clear_cached_key("p");
    assert!(!m.has_key("p"));
    assert_eq!(m.cached_key_count(), 1);
    m.clear_all_cached_keys();
    assert_eq!(m.cached_key_count(), 0);
}

// ---------- security headers ----------

#[test]
fn default_headers_pass_validation() {
    let b = SecurityHeadersBuilder::default();
    let headers = b.build();
    assert_eq!(headers.len(), 7);
    assert_eq!(b.get_header("X-Frame-Options"), Some("DENY"));
    assert_eq!(b.get_header("X-Content-Type-Options"), Some("nosniff"));
    assert!(b.has_header("Content-Security-Policy"));
    assert!(!b.has_header("X-Nope"));
    assert!(b.get_header("X-Nope").is_none());
    SecurityHeadersValidator::validate(&headers).unwrap();
    for (k, v) in &headers {
        assert!(SecurityHeadersValidator::is_secure_header(k, v), "{k}: {v}");
    }
}

#[test]
fn builder_edits_and_validator_reports_missing() {
    let mut b = SecurityHeadersBuilder::new();
    b.add_header("X-Custom", "1")
        .remove_header("X-Frame-Options")
        .remove_header("Referrer-Policy");
    assert_eq!(b.get_header("X-Custom"), Some("1"));
    let errs = SecurityHeadersValidator::validate(&b.build()).unwrap_err();
    assert_eq!(
        errs,
        [
            "Missing required header: X-Frame-Options",
            "Missing required header: Referrer-Policy"
        ]
    );
    assert_eq!(
        SecurityHeadersValidator::validate(&HashMap::new())
            .unwrap_err()
            .len(),
        4
    );
    b.add_header("X-Frame-Options", "SAMEORIGIN");
    assert_eq!(b.get_header("X-Frame-Options"), Some("SAMEORIGIN"));
}

#[test]
fn secure_header_value_rules() {
    let ok = SecurityHeadersValidator::is_secure_header;
    assert!(ok("X-Frame-Options", "DENY") && ok("X-Frame-Options", "SAMEORIGIN"));
    assert!(!ok("X-Frame-Options", "ALLOWALL"));
    assert!(ok("X-Content-Type-Options", "nosniff") && !ok("X-Content-Type-Options", "sniff"));
    for v in [
        "no-referrer",
        "same-origin",
        "strict-origin",
        "unsafe-url",
        "origin",
    ] {
        assert!(ok("Referrer-Policy", v), "{v}");
    }
    assert!(!ok("Referrer-Policy", "whatever"));
    assert!(ok(
        "Strict-Transport-Security",
        "max-age=31536000; includeSubDomains"
    ));
    assert!(!ok("Strict-Transport-Security", "max-age=10"));
    assert!(!ok("Strict-Transport-Security", "includeSubDomains"));
    assert!(ok("Content-Security-Policy", "default-src 'self'"));
    assert!(ok("Anything-Else", "whatever"));
}

// ---------- response cache ----------

#[test]
fn cache_roundtrip_invalidate_and_clear() {
    let dir = tempfile::tempdir().unwrap();
    let cache = ProviderCache::new(dir.path(), 3600).unwrap();
    let req = request("m");
    assert!(cache.get("openai", "m", &req).unwrap().is_none());

    let resp = response("cached text");
    cache.set("openai", "m", &req, &resp).unwrap();
    let hit = cache.get("openai", "m", &req).unwrap().unwrap();
    assert_eq!(hit.content, "cached text");
    assert_eq!(hit.usage.total_tokens, 1500);

    // keys are scoped by provider, model and request body
    assert!(cache.get("anthropic", "m", &req).unwrap().is_none());
    assert!(cache.get("openai", "other", &req).unwrap().is_none());
    let mut other_req = request("m");
    other_req.messages[0].content = "different".into();
    assert!(cache.get("openai", "m", &other_req).unwrap().is_none());

    assert!(cache.invalidate("openai", "m", &req).unwrap());
    assert!(cache.get("openai", "m", &req).unwrap().is_none());
    assert!(!cache.invalidate("openai", "m", &req).unwrap());

    cache.set("openai", "m", &req, &resp).unwrap();
    cache.set("openai", "m", &other_req, &resp).unwrap();
    cache.clear().unwrap();
    assert!(cache.get("openai", "m", &req).unwrap().is_none());
    assert!(cache.get("openai", "m", &other_req).unwrap().is_none());
    cache.cleanup_expired().unwrap();
}

#[test]
fn cache_persists_across_instances() {
    let dir = tempfile::tempdir().unwrap();
    let req = request("m");
    ProviderCache::new(dir.path(), 3600)
        .unwrap()
        .set("p", "m", &req, &response("persisted"))
        .unwrap();
    let again = ProviderCache::new(dir.path(), 3600).unwrap();
    assert_eq!(
        again.get("p", "m", &req).unwrap().unwrap().content,
        "persisted"
    );
}

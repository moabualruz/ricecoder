//! ConfigurationManager precedence, merging and validation.

mod common;

use std::{path::PathBuf, time::Duration};

use common::MockProvider;
use ricecoder_providers::{
    config::ConfigurationManager, models::ProviderSettings, provider::ProviderRegistry,
    ProviderError,
};
use serial_test::serial;

const KEYS: [&str; 5] = [
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GOOGLE_API_KEY",
    "OLLAMA_API_KEY",
    "RICECODER_PROVIDER_CUSTOMX",
];

struct EnvGuard(Vec<(&'static str, Option<String>)>);

impl EnvGuard {
    fn clean() -> Self {
        let saved = KEYS
            .iter()
            .chain(["HOME"].iter())
            .map(|k| (*k, std::env::var(k).ok()))
            .collect();
        for k in KEYS {
            std::env::remove_var(k);
        }
        EnvGuard(saved)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.0 {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

fn write(dir: &tempfile::TempDir, name: &str, yaml: &str) -> PathBuf {
    let p = dir.path().join(name);
    std::fs::write(&p, yaml).unwrap();
    p
}

fn settings(key: Option<&str>) -> ProviderSettings {
    ProviderSettings {
        api_key: key.map(str::to_string),
        ..Default::default()
    }
}

const FULL: &str = "defaults:\n  provider: anthropic\n  model: claude-x\n  per_command:\n    gen: claude-y\n  per_action:\n    analysis: claude-z\nproviders:\n  anthropic:\n    api_key: test-key\n    base_url: http://localhost:1\n    retry_count: 4\n    timeout:\n      secs: 9\n      nanos: 0\n";

#[test]
fn defaults() {
    let m = ConfigurationManager::default();
    assert_eq!(
        (m.default_provider(), m.default_model()),
        ("openai", "gpt-4")
    );
    assert!(m.config().providers.is_empty());
    assert!(m.get_provider_settings("openai").is_none());
}

#[test]
fn paths() {
    assert_eq!(
        ConfigurationManager::get_project_config_path(),
        PathBuf::from("./.agent/config.yaml")
    );
    assert!(ConfigurationManager::get_global_config_path()
        .ends_with("Documents/.ricecoder/config.yaml"));
}

#[test]
fn load_from_file_replaces_and_merge_preserves() {
    let dir = tempfile::tempdir().unwrap();
    let full = write(&dir, "full.yaml", FULL);
    let mut m = ConfigurationManager::new();
    m.load_from_file(&full).unwrap();
    assert_eq!(
        (m.default_provider(), m.default_model()),
        ("anthropic", "claude-x")
    );
    let s = m.get_provider_settings("anthropic").unwrap();
    assert_eq!(s.api_key.as_deref(), Some("test-key"));
    assert_eq!(s.base_url.as_deref(), Some("http://localhost:1"));
    assert_eq!(s.timeout, Some(Duration::from_secs(9)));
    assert_eq!(s.retry_count, Some(4));

    let overlay = write(
        &dir,
        "overlay.yaml",
        "defaults:\n  provider: ''\n  model: other\n  per_command:\n    review: m2\n  per_action: {}\nproviders:\n  anthropic:\n    base_url: http://localhost:2\n  openai:\n    api_key: test-key-2\n",
    );
    m.merge_from_file(&overlay).unwrap();
    assert_eq!(
        m.default_provider(),
        "anthropic",
        "empty provider keeps existing"
    );
    assert_eq!(m.default_model(), "other");
    assert_eq!(m.config().defaults.per_command.len(), 2);
    assert_eq!(
        m.config()
            .defaults
            .per_action
            .get("analysis")
            .map(String::as_str),
        Some("claude-z")
    );
    let s = m.get_provider_settings("anthropic").unwrap();
    assert_eq!(s.api_key.as_deref(), Some("test-key"));
    assert_eq!(s.base_url.as_deref(), Some("http://localhost:2"));
    assert_eq!(s.retry_count, Some(4));
    assert_eq!(
        m.get_provider_settings("openai")
            .unwrap()
            .api_key
            .as_deref(),
        Some("test-key-2")
    );
}

#[test]
fn file_errors_and_missing_files() {
    let dir = tempfile::tempdir().unwrap();
    let bad = write(&dir, "bad.yaml", "defaults: [oops");
    let mut m = ConfigurationManager::new();
    for r in [m.load_from_file(&bad), m.merge_from_file(&bad)] {
        match r.unwrap_err() {
            ProviderError::ConfigError(msg) => assert!(msg.contains("parse")),
            e => panic!("{e:?}"),
        }
    }
    let missing = dir.path().join("none.yaml");
    m.load_from_file(&missing).unwrap();
    m.merge_from_file(&missing).unwrap();
    assert_eq!(m.default_provider(), "openai");
    // a directory exists but cannot be read as a file
    assert!(
        matches!(m.load_from_file(&dir.path().to_path_buf()).unwrap_err(), ProviderError::ConfigError(msg) if msg.contains("read"))
    );
    assert!(
        matches!(m.merge_from_file(&dir.path().to_path_buf()).unwrap_err(), ProviderError::ConfigError(msg) if msg.contains("read"))
    );
}

#[test]
#[serial]
fn env_overrides_and_api_key_lookup() {
    let _g = EnvGuard::clean();
    let mut m = ConfigurationManager::new();
    m.config_mut()
        .providers
        .insert("openai".into(), settings(Some("file-key")));
    std::env::set_var("OPENAI_API_KEY", "env-key");
    std::env::set_var("GOOGLE_API_KEY", "g-key");
    std::env::set_var("RICECODER_PROVIDER_CUSTOMX", "x-key");
    m.load_from_env().unwrap();
    assert_eq!(
        m.get_provider_settings("openai")
            .unwrap()
            .api_key
            .as_deref(),
        Some("env-key")
    );
    assert_eq!(
        m.get_provider_settings("google")
            .unwrap()
            .api_key
            .as_deref(),
        Some("g-key")
    );
    assert_eq!(
        m.get_provider_settings("customx")
            .unwrap()
            .api_key
            .as_deref(),
        Some("x-key")
    );
    assert!(m.get_provider_settings("anthropic").is_none());
    // RICECODER_PROVIDER_* wins over existing entry too
    std::env::set_var("RICECODER_PROVIDER_CUSTOMX", "x-key-2");
    m.load_from_env().unwrap();
    assert_eq!(m.get_api_key("customx").unwrap(), "x-key-2");

    // api key lookup: config first, then env, then error naming the variable
    assert_eq!(m.get_api_key("google").unwrap(), "g-key");
    std::env::set_var("OLLAMA_API_KEY", "o-key");
    assert_eq!(m.get_api_key("ollama").unwrap(), "o-key");
    match m.get_api_key("anthropic").unwrap_err() {
        ProviderError::ConfigError(msg) => assert!(msg.contains("ANTHROPIC_API_KEY")),
        e => panic!("{e:?}"),
    }
}

#[test]
#[serial]
fn load_with_precedence_global_then_env() {
    let _g = EnvGuard::clean();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("Documents/.ricecoder")).unwrap();
    std::fs::write(home.path().join("Documents/.ricecoder/config.yaml"), FULL).unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var("ANTHROPIC_API_KEY", "env-key");
    let mut m = ConfigurationManager::new();
    m.load_with_precedence().unwrap();
    assert_eq!(m.default_provider(), "anthropic");
    assert_eq!(
        m.get_provider_settings("anthropic")
            .unwrap()
            .api_key
            .as_deref(),
        Some("env-key")
    );
    assert_eq!(
        m.get_provider_settings("anthropic").unwrap().retry_count,
        Some(4)
    );
}

#[test]
#[serial]
fn validation_rules() {
    let _g = EnvGuard::clean();
    let mut m = ConfigurationManager::new();
    let err = |m: &ConfigurationManager| match m.validate().unwrap_err() {
        ProviderError::ConfigError(s) => s,
        e => panic!("{e:?}"),
    };
    assert!(err(&m).contains("No providers"));

    m.config_mut()
        .providers
        .insert("anthropic".into(), settings(Some("test-key")));
    assert!(err(&m).contains("Default provider 'openai'"));

    m.config_mut().defaults.provider = "anthropic".into();
    m.validate().unwrap();

    m.config_mut()
        .providers
        .insert("google".into(), settings(None));
    assert!(err(&m).contains("GOOGLE_API_KEY"));
    std::env::set_var("GOOGLE_API_KEY", "test-key");
    m.validate().unwrap();

    m.config_mut()
        .providers
        .get_mut("anthropic")
        .unwrap()
        .timeout = Some(Duration::ZERO);
    assert!(err(&m).contains("timeout"));
    m.config_mut()
        .providers
        .get_mut("anthropic")
        .unwrap()
        .timeout = Some(Duration::from_secs(1));
    m.config_mut()
        .providers
        .get_mut("anthropic")
        .unwrap()
        .retry_count = Some(11);
    assert!(err(&m).contains("retry count"));
    m.config_mut()
        .providers
        .get_mut("anthropic")
        .unwrap()
        .retry_count = Some(10);
    m.validate().unwrap();

    m.config_mut()
        .defaults
        .per_command
        .insert("deploy".into(), "m".into());
    assert!(err(&m).contains("per_command") && err(&m).contains("deploy"));
    m.config_mut().defaults.per_command.clear();
    for c in ["gen", "refactor", "review"] {
        m.config_mut()
            .defaults
            .per_command
            .insert(c.into(), "m".into());
    }
    m.config_mut()
        .defaults
        .per_action
        .insert("sleeping".into(), "m".into());
    assert!(err(&m).contains("per_action") && err(&m).contains("sleeping"));
    m.config_mut().defaults.per_action.clear();
    m.config_mut()
        .defaults
        .per_action
        .insert("analysis".into(), "m".into());
    m.config_mut()
        .defaults
        .per_action
        .insert("generation".into(), "m".into());
    m.validate().unwrap();
}

#[test]
#[serial]
fn validate_with_registry_checks_models() {
    let _g = EnvGuard::clean();
    let mut reg = ProviderRegistry::new();
    reg.register(MockProvider::new("anthropic").arc()).unwrap();
    let mut m = ConfigurationManager::new();
    m.config_mut().defaults.provider = "anthropic".into();
    m.config_mut().defaults.model = "missing".into();
    m.config_mut()
        .providers
        .insert("anthropic".into(), settings(Some("test-key")));
    let err = |m: &ConfigurationManager, r: &ProviderRegistry| match m
        .validate_with_registry(r)
        .unwrap_err()
    {
        ProviderError::ConfigError(s) => s,
        e => panic!("{e:?}"),
    };
    assert!(err(&m, &reg).contains("Default model 'missing'"));
    m.config_mut().defaults.model = "anthropic-model".into();
    m.validate_with_registry(&reg).unwrap();

    m.config_mut()
        .defaults
        .per_command
        .insert("gen".into(), "nope".into());
    assert!(err(&m, &reg).contains("command 'gen'"));
    m.config_mut()
        .defaults
        .per_command
        .insert("gen".into(), "anthropic-model".into());
    m.config_mut()
        .defaults
        .per_action
        .insert("analysis".into(), "nope".into());
    assert!(err(&m, &reg).contains("action 'analysis'"));
    m.config_mut()
        .defaults
        .per_action
        .insert("analysis".into(), "anthropic-model".into());
    m.validate_with_registry(&reg).unwrap();

    let empty = ProviderRegistry::new();
    assert!(matches!(
        m.validate_with_registry(&empty).unwrap_err(),
        ProviderError::NotFound(_)
    ));
}

#[test]
fn merge_accepts_partial_override_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut m = ConfigurationManager::new();
    m.load_from_file(&write(&dir, "full.yaml", FULL)).unwrap();
    let partial = write(&dir, "partial.yaml", "defaults:\n  model: only-model\n");
    m.merge_from_file(&partial).unwrap();
    assert_eq!(m.default_model(), "only-model");
    assert_eq!(m.default_provider(), "anthropic");
    assert_eq!(
        m.config()
            .defaults
            .per_command
            .get("gen")
            .map(String::as_str),
        Some("claude-y")
    );

    let providers_only = write(
        &dir,
        "providers.yaml",
        "providers:\n  openai:\n    api_key: test-key\n",
    );
    m.merge_from_file(&providers_only).unwrap();
    assert!(m.get_provider_settings("openai").is_some());
}

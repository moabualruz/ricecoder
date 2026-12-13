//! ProviderIntegration state handling and validation.

use std::sync::{Arc, Mutex};

use ricecoder_providers::{ProviderError, ProviderIntegration};

#[test]
fn new_is_empty_with_streaming_on() {
    let i = ProviderIntegration::default();
    assert!(i.is_streaming_enabled());
    assert!(!i.has_provider() && !i.has_model());
    assert_eq!(i.provider_display_name(), "No Provider");
    assert_eq!(i.model_display_name(), "No Model");
    assert_eq!(i.info_string(), "No Provider");
    i.validate().unwrap();
}

#[test]
fn display_names_and_info_string() {
    let cases = [
        ("openai", "OpenAI"),
        ("anthropic", "Anthropic"),
        ("ollama", "Ollama"),
        ("google", "Google"),
        ("zen", "Zen"),
        ("custom", "custom"),
    ];
    for (id, name) in cases {
        let mut i = ProviderIntegration::new();
        i.set_provider(id.to_string());
        assert_eq!(i.provider(), Some(id));
        assert_eq!(i.provider_display_name(), name);
        assert_eq!(i.info_string(), name);
    }
    let mut i = ProviderIntegration::with_provider(Some("openai".into()), None);
    i.set_model("gpt-4".into());
    assert_eq!(i.model(), Some("gpt-4"));
    assert_eq!(i.model_display_name(), "gpt-4");
    assert_eq!(i.info_string(), "OpenAI (gpt-4)");
    let only_model = ProviderIntegration::with_provider(None, Some("gpt-4".into()));
    assert_eq!(only_model.info_string(), "No Provider");
    assert!(only_model.has_model() && !only_model.has_provider());
}

#[test]
fn validation_checks_provider_then_model() {
    let ok =
        ProviderIntegration::with_provider(Some("anthropic".into()), Some("claude-3-haiku".into()));
    ok.validate().unwrap();
    ProviderIntegration::with_provider(Some("ollama".into()), None)
        .validate()
        .unwrap();

    let bad_provider = ProviderIntegration::with_provider(Some("nope".into()), Some("x".into()));
    assert_eq!(
        bad_provider.validate().unwrap_err(),
        ProviderError::NotFound("nope".into())
    );
    let bad_model = ProviderIntegration::with_provider(Some("openai".into()), Some("gpt-9".into()));
    assert_eq!(
        bad_model.validate().unwrap_err(),
        ProviderError::InvalidModel("gpt-9".into())
    );

    for p in ProviderIntegration::available_providers() {
        assert!(
            !ProviderIntegration::available_models_for_provider(p).is_empty(),
            "{p}"
        );
    }
    assert!(ProviderIntegration::available_models_for_provider("nope").is_empty());
    assert_eq!(
        ProviderIntegration::available_models_for_provider("google"),
        ["gemini-pro", "palm-2"]
    );
}

#[test]
fn streaming_toggle_handler_and_clone() {
    let mut i = ProviderIntegration::new();
    i.handle_token("dropped".into());
    i.set_streaming_enabled(false);
    assert!(!i.is_streaming_enabled());

    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    i.set_stream_handler(Box::new(move |t| sink.lock().unwrap().push(t)));
    i.handle_token("a".into());
    i.handle_token("b".into());
    assert_eq!(*seen.lock().unwrap(), ["a", "b"]);

    i.set_provider("zen".into());
    let c = i.clone();
    assert_eq!(c.provider(), Some("zen"));
    assert!(!c.is_streaming_enabled());
    c.handle_token("ignored".into());
    assert_eq!(
        seen.lock().unwrap().len(),
        2,
        "clones do not carry the stream handler"
    );
}

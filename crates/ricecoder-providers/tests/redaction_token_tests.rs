//! Redaction filter and token counter behavior.

use ricecoder_providers::{
    contains_sensitive_info, redact, Redacted, RedactionFilter, TokenCounter, TokenCounterTrait,
};

fn dummy(prefix: &str) -> String {
    format!("{prefix}{}", "A1b2".repeat(6))
}

#[test]
fn redacts_provider_key_formats() {
    let f = RedactionFilter::new();
    let openai = dummy("sk-");
    let out = f.redact(&format!("failed with key {openai} today"));
    assert_eq!(out, "failed with key [REDACTED_OPENAI_KEY] today");
    assert!(!out.contains(&openai));

    let anthropic = dummy("sk-ant-");
    let out = f.redact(&anthropic);
    assert_eq!(out, "[REDACTED_ANTHROPIC_KEY]");

    // short sk- strings are not keys
    assert_eq!(f.redact("sk-short"), "sk-short");
}

#[test]
fn redacts_assignments_headers_and_env_vars() {
    let f = RedactionFilter::default();
    assert_eq!(f.redact("api_key=abc123 next"), "api_key=[REDACTED] next");
    assert_eq!(
        f.redact("API-KEY = abc123, rest"),
        "API-KEY=[REDACTED], rest"
    );
    assert_eq!(f.redact("password=hunter2;x"), "password=[REDACTED];x");
    assert_eq!(f.redact("token=zzz"), "token=[REDACTED]");
    assert_eq!(
        f.redact("curl -H 'Bearer abc.def-ghi'"),
        "curl -H 'Bearer [REDACTED]'"
    );
    assert_eq!(
        f.redact("authorization: basic-credential"),
        "Authorization: [REDACTED]"
    );
    assert_eq!(
        f.redact("OPENAI_API_KEY=notarealvalue and GROQ_API_KEY = other"),
        "OPENAI_API_KEY=[REDACTED] and GROQ_API_KEY=[REDACTED]"
    );
    assert_eq!(f.redact("nothing secret here"), "nothing secret here");
}

#[test]
fn detection_matches_redaction() {
    let f = RedactionFilter::new();
    assert!(f.contains_sensitive_info(&dummy("sk-")));
    assert!(f.contains_sensitive_info("secret=1"));
    assert!(f.contains_sensitive_info("Bearer abc"));
    assert!(!f.contains_sensitive_info("hello world"));
    assert!(contains_sensitive_info("password=x"));
    assert!(!contains_sensitive_info("plain text"));
    assert_eq!(redact("token=abc"), "token=[REDACTED]");
}

#[test]
fn custom_patterns_apply_and_bad_regex_is_rejected() {
    let mut f = RedactionFilter::new();
    f.add_pattern(r"ssn-\d{3}", "[SSN]").unwrap();
    assert_eq!(f.redact("id ssn-123 ok"), "id [SSN] ok");
    assert!(f.contains_sensitive_info("ssn-999"));
    assert!(f.add_pattern("(unclosed", "x").is_err());
}

#[test]
fn redacted_wrapper_hides_values_in_debug_and_display() {
    let secret = format!("token=abc {}", dummy("sk-"));
    let wrapped = Redacted(secret.clone());
    let dbg = format!("{wrapped:?}");
    assert!(
        !dbg.contains("abc") && !dbg.contains(&dummy("sk-")),
        "{dbg}"
    );
    assert!(dbg.contains("[REDACTED"));
    let shown = format!("{}", Redacted("api_key=zzz"));
    assert_eq!(shown, "api_key=[REDACTED]");
}

// ---------- token counter ----------

#[test]
fn token_estimates_are_char_quarter_with_floor_of_one() {
    let t = TokenCounter::default();
    assert_eq!(t.count_tokens_openai("", "m"), 0);
    assert_eq!(t.count_tokens_openai("a", "m"), 1);
    assert_eq!(t.count_tokens_openai("abcd", "m"), 1);
    assert_eq!(t.count_tokens_openai("abcde", "m"), 2);
    assert_eq!(t.count_tokens_openai(&"x".repeat(400), "m"), 100);
    assert_eq!(t.count("abcdefgh", "m").unwrap(), 2);
}

#[test]
fn token_cache_is_keyed_by_model_and_content() {
    let t = TokenCounter::new();
    assert_eq!(t.cache_size(), 0);
    t.count_tokens_openai("hello", "a");
    t.count_tokens_openai("hello", "a");
    assert_eq!(t.cache_size(), 1);
    t.count_tokens_openai("hello", "b");
    t.count_tokens_openai("other", "a");
    assert_eq!(t.cache_size(), 3);
    t.clear_cache();
    assert_eq!(t.cache_size(), 0);
}

#[test]
fn token_counter_trait_object() {
    let t: Box<dyn TokenCounterTrait> = Box::new(TokenCounter::new());
    assert_eq!(t.count_tokens("12345678", "m").unwrap(), 2);
    assert_eq!(t.cache_size(), 1);
    t.clear_cache();
    assert_eq!(t.cache_size(), 0);
}

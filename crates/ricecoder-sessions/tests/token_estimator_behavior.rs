//! Token estimation, limits and cost tracking. Custom model names keep these
//! tests independent of any locally installed model catalog.

use ricecoder_sessions::{
    is_overflow, max_output_tokens, Message, MessageRole, ModelPricing, TokenEstimator,
    TokenLimitStatus, OUTPUT_TOKEN_MAX, PRUNE_MINIMUM, PRUNE_PROTECT,
};

fn priced(estimator: &mut TokenEstimator, model: &str) {
    estimator.add_pricing(
        model,
        ModelPricing {
            input_per_1m: 1_000_000.0,
            output_per_1m: 2_000_000.0,
            cache_read_per_1m: Some(500_000.0),
            cache_write_per_1m: Some(1_250_000.0),
            max_tokens: 1000,
            max_output_tokens: Some(100),
            experimental_over_200k: None,
        },
    );
}

#[test]
fn default_pricing_matches_the_documented_gpt_35_defaults() {
    let p = ModelPricing::default();
    assert_eq!(p.input_per_1m, 1500.0);
    assert_eq!(p.output_per_1m, 2000.0);
    assert_eq!(p.max_tokens, 4096);
    assert_eq!(p.max_output_tokens, Some(4096));
    assert!(p.cache_read_per_1m.is_none() && p.experimental_over_200k.is_none());
}

#[test]
fn default_model_can_be_overridden() {
    let e = TokenEstimator::new();
    assert_eq!(e.default_model(), "gpt-3.5-turbo");
    let e = e.with_default_model("custom-default");
    assert_eq!(e.default_model(), "custom-default");
    assert!(!TokenEstimator::default().pricing().is_empty());
}

#[test]
fn estimates_count_tokens_characters_and_cost() {
    let mut e = TokenEstimator::new();
    priced(&mut e, "m-priced");
    let est = e.estimate_tokens("hello world", Some("m-priced")).unwrap();
    assert_eq!(est.tokens, 2);
    assert_eq!(est.characters, 11);
    assert_eq!(est.model, "m-priced");
    // 1M USD per 1M tokens: cost equals the token count
    assert!((est.estimated_cost.unwrap() - 2.0).abs() < 1e-9);

    let none = e
        .estimate_tokens("hello world", Some("no-pricing"))
        .unwrap();
    assert!(none.estimated_cost.is_none());
    let default_model = e.estimate_tokens("", None).unwrap();
    assert_eq!(default_model.tokens, 0);
    assert_eq!(default_model.model, "gpt-3.5-turbo");
}

#[test]
fn characters_are_counted_as_chars_not_bytes() {
    let mut e = TokenEstimator::new();
    let est = e.estimate_tokens("h\u{e9}llo", Some("x")).unwrap();
    assert_eq!(est.characters, 5);
}

#[test]
fn gpt_prefixed_models_use_their_own_tokenizer_and_unknown_ones_fall_back() {
    let mut e = TokenEstimator::new();
    let gpt4 = e.estimate_tokens("hello world", Some("gpt-4")).unwrap();
    let other = e.estimate_tokens("hello world", Some("claude-x")).unwrap();
    assert_eq!(gpt4.tokens, other.tokens);
    let prefixed = e
        .estimate_tokens("hello world", Some("gpt-4-turbo-custom"))
        .unwrap();
    assert_eq!(prefixed.tokens, gpt4.tokens);
}

#[test]
fn conversation_estimates_include_role_prefixes() {
    let mut e = TokenEstimator::new();
    let msgs = vec![
        Message::new(MessageRole::User, "hello".into()),
        Message::new(MessageRole::Assistant, "world".into()),
    ];
    let est = e.estimate_conversation_tokens(&msgs, Some("m")).unwrap();
    assert_eq!(
        est.characters,
        "user: hello\nassistant: world".chars().count()
    );
    let direct = e
        .estimate_tokens("user: hello\nassistant: world", Some("m"))
        .unwrap();
    assert_eq!(est.tokens, direct.tokens);
    assert_eq!(
        e.estimate_conversation_tokens(&[], Some("m"))
            .unwrap()
            .tokens,
        0
    );
}

#[test]
fn limit_status_thresholds_are_75_and_90_percent() {
    let mut e = TokenEstimator::new();
    priced(&mut e, "m");
    assert_eq!(e.check_token_limits(0, "m"), TokenLimitStatus::Normal);
    assert_eq!(e.check_token_limits(749, "m"), TokenLimitStatus::Normal);
    assert_eq!(e.check_token_limits(750, "m"), TokenLimitStatus::Warning);
    assert_eq!(e.check_token_limits(899, "m"), TokenLimitStatus::Warning);
    assert_eq!(e.check_token_limits(900, "m"), TokenLimitStatus::Critical);
    assert_eq!(e.check_token_limits(5000, "m"), TokenLimitStatus::Critical);
    assert_eq!(
        e.check_token_limits(1, "unpriced"),
        TokenLimitStatus::Unknown
    );
    assert!(e.get_pricing("m").is_some());
    assert!(e.get_pricing("unpriced").is_none());
}

#[test]
fn limit_status_has_distinct_colors_and_symbols() {
    use TokenLimitStatus::*;
    assert_eq!(Normal.color(), "green");
    assert_eq!(Warning.color(), "yellow");
    assert_eq!(Critical.color(), "red");
    assert_eq!(Unknown.color(), "gray");
    let symbols = [
        Normal.symbol(),
        Warning.symbol(),
        Critical.symbol(),
        Unknown.symbol(),
    ];
    for (i, a) in symbols.iter().enumerate() {
        for b in &symbols[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn tracker_accumulates_tokens_and_cost_per_category() {
    let mut e = TokenEstimator::new();
    priced(&mut e, "m");
    let mut t = e.create_usage_tracker("m").unwrap();
    assert_eq!(t.token_limit, 1000);
    t.record_prompt(100); // 100 * $1 per token
    t.record_completion(50); // 50 * $2
    t.record_cache_read(10); // 10 * $0.5
    t.record_cache_write(4); // 4 * $1.25
    t.record_reasoning(5); // 5 * $2

    let u = t.current_usage();
    assert_eq!(u.prompt_tokens, 100 + 10 + 4);
    assert_eq!(u.completion_tokens, 50 + 5);
    assert_eq!(u.total_tokens, 169);
    assert_eq!(u.model, "m");
    assert_eq!(u.token_limit, 1000);
    let expected = 100.0 + 100.0 + 5.0 + 5.0 + 10.0;
    assert!(
        (u.estimated_cost - expected).abs() < 1e-6,
        "{}",
        u.estimated_cost
    );
    assert!((t.usage_percentage() - 16.9).abs() < 1e-9);
}

#[test]
fn cache_tokens_are_free_when_the_model_has_no_cache_pricing() {
    let e = TokenEstimator::new();
    let mut t = e.create_usage_tracker("unpriced-model").unwrap();
    t.record_cache_read(1000);
    t.record_cache_write(1000);
    assert_eq!(t.total_tokens, 2000);
    assert_eq!(t.estimated_cost, 0.0);
    assert_eq!(t.token_limit, ModelPricing::default().max_tokens);
}

#[test]
fn tracker_limit_status_reset_and_zero_limit() {
    let mut e = TokenEstimator::new();
    priced(&mut e, "m");
    let mut t = e.create_usage_tracker("m").unwrap();
    assert_eq!(t.limit_status(), TokenLimitStatus::Normal);
    t.record_prompt(800);
    assert_eq!(t.limit_status(), TokenLimitStatus::Warning);
    t.record_prompt(150);
    assert_eq!(t.limit_status(), TokenLimitStatus::Critical);
    t.reset();
    assert_eq!(t.total_tokens, 0);
    assert_eq!(t.prompt_tokens + t.completion_tokens, 0);
    assert_eq!(t.estimated_cost, 0.0);
    assert_eq!(t.limit_status(), TokenLimitStatus::Normal);

    t.token_limit = 0;
    t.record_prompt(10);
    assert_eq!(t.usage_percentage(), 0.0);
}

#[test]
fn overflow_reserves_the_output_budget() {
    // limit 100_000, output budget capped at 32_000 => usable 68_000
    assert!(!is_overflow(60_000, 0, 8_000, 100_000, None));
    assert!(is_overflow(60_000, 0, 8_001, 100_000, None));
    assert!(is_overflow(50_000, 18_001, 0, 100_000, Some(50_000)));
    // a smaller model output limit frees more of the window
    assert!(!is_overflow(90_000, 0, 0, 100_000, Some(10_000)));
    assert!(is_overflow(90_001, 0, 0, 100_000, Some(10_000)));
    // unknown (zero) context never overflows; tiny windows saturate to zero
    assert!(!is_overflow(usize::MAX / 2, 0, 0, 0, None));
    assert!(is_overflow(1, 0, 0, 10, None));
}

#[test]
fn output_budget_is_capped_at_the_global_maximum() {
    assert_eq!(max_output_tokens(None), OUTPUT_TOKEN_MAX);
    assert_eq!(max_output_tokens(Some(1_000)), 1_000);
    assert_eq!(max_output_tokens(Some(1_000_000)), OUTPUT_TOKEN_MAX);
    const { assert!(PRUNE_PROTECT > PRUNE_MINIMUM) };
}

#[test]
fn estimate_and_usage_types_serialize() {
    let mut e = TokenEstimator::new();
    let est = e.estimate_tokens("abc", Some("m")).unwrap();
    let v = serde_json::to_value(&est).unwrap();
    assert_eq!(v["characters"], 3);
    let t = e.create_usage_tracker("m").unwrap();
    let v = serde_json::to_value(t.current_usage()).unwrap();
    assert_eq!(v["total_tokens"], 0);
    let p = serde_json::to_value(ModelPricing::default()).unwrap();
    assert!(
        p.get("cache_read_per_1m").is_none(),
        "None fields are skipped"
    );
}

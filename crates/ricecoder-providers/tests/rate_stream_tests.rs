//! Rate limiter, backoff and simulated streams.

use std::time::Duration;

use ricecoder_providers::{
    simulate_stream, simulate_word_stream, ExponentialBackoff, RateLimiterRegistry,
    SimulatedStream, TokenBucketLimiter, WordStream,
};

// ---------- token bucket ----------

#[test]
fn bucket_starts_full_and_drains() {
    let mut b = TokenBucketLimiter::new(0.001, 3.0);
    assert!(b.try_acquire(1.0));
    assert!(b.try_acquire(2.0));
    assert!(!b.try_acquire(1.0), "bucket is empty");
    assert!(b.current_tokens() < 0.1);
}

#[test]
fn bucket_never_exceeds_capacity_and_rejects_oversized_requests() {
    let mut b = TokenBucketLimiter::new(1000.0, 5.0);
    assert!(!b.try_acquire(6.0));
    assert!(b.current_tokens() <= 5.0);
    assert!(b.try_acquire(5.0));
}

#[test]
fn time_until_available_reflects_deficit() {
    let mut b = TokenBucketLimiter::new(2.0, 10.0);
    assert_eq!(b.time_until_available(10.0), Duration::ZERO);
    assert!(b.try_acquire(10.0));
    let wait = b.time_until_available(4.0);
    // needs 4 tokens at 2 tokens/s, minus whatever refilled in between
    assert!(
        wait <= Duration::from_secs(2) && wait > Duration::from_millis(1900),
        "{wait:?}"
    );
}

#[tokio::test]
async fn acquire_waits_for_refill() {
    let mut b = TokenBucketLimiter::new(100.0, 1.0);
    assert!(b.try_acquire(1.0));
    b.acquire(1.0).await;
    assert!(b.current_tokens() < 1.0);
}

// ---------- backoff ----------

#[test]
fn backoff_grows_within_jitter_and_caps() {
    let mut b =
        ExponentialBackoff::new(Duration::from_millis(100), Duration::from_millis(500), 2.0);
    let within = |d: Duration, base_ms: f64| {
        let ms = d.as_secs_f64() * 1000.0;
        assert!(
            ms >= base_ms * 0.9 - 1e-6 && ms <= base_ms * 1.1 + 1e-6,
            "{ms} not within 10% of {base_ms}"
        );
    };
    within(b.next_delay(), 100.0);
    within(b.next_delay(), 200.0);
    within(b.next_delay(), 400.0);
    within(b.next_delay(), 500.0);
    within(b.next_delay(), 500.0);
    assert_eq!(b.attempt(), 5);
    b.reset();
    assert_eq!(b.attempt(), 0);
    within(b.next_delay(), 100.0);
}

// ---------- registry ----------

#[test]
fn registry_allows_unregistered_and_enforces_registered() {
    let r = RateLimiterRegistry::default();
    assert!(r.try_acquire("unknown", 1_000_000.0));
    r.register("p", TokenBucketLimiter::new(0.001, 2.0));
    assert!(r.try_acquire("p", 2.0));
    assert!(!r.try_acquire("p", 1.0));
    assert!(r.try_acquire("other", 1.0));
}

#[tokio::test(start_paused = true)]
async fn registry_acquire_returns_immediately_when_unlimited() {
    let r = RateLimiterRegistry::new();
    r.acquire("nobody", 5.0).await;
    r.register("p", TokenBucketLimiter::new(1.0, 5.0));
    r.acquire("p", 5.0).await;
}

// ---------- simulated streams ----------

#[tokio::test(start_paused = true)]
async fn char_stream_yields_each_character_then_ends() {
    let mut s = simulate_stream("héy".to_string(), 5);
    assert_eq!(s.text(), "héy");
    assert_eq!(s.position(), 0);
    assert_eq!(s.next().await.as_deref(), Some("h"));
    assert_eq!(s.position(), 1);
    assert_eq!(s.collect_all().await, ["é", "y"]);
    assert_eq!(s.next().await, None);
    s.reset();
    assert_eq!(s.position(), 0);
    assert_eq!(s.collect_all().await.concat(), "héy");
}

#[tokio::test(start_paused = true)]
async fn empty_char_stream_ends_immediately() {
    let mut s = SimulatedStream::new(String::new(), 1);
    assert_eq!(s.next().await, None);
    assert!(s.collect_all().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn word_stream_splits_on_whitespace_with_trailing_space() {
    let mut w = simulate_word_stream("one  two\tthree\nfour".to_string(), 3);
    assert_eq!(w.next().await.as_deref(), Some("one "));
    assert_eq!(w.collect_all().await, ["two ", "three ", "four "]);
    assert_eq!(w.next().await, None);
    let mut empty = WordStream::new("   ".to_string(), 1);
    assert!(empty.collect_all().await.is_empty());
}

#[test]
fn registry_hands_out_the_registered_limiter() {
    let r = RateLimiterRegistry::new();
    r.register("p", TokenBucketLimiter::new(0.001, 2.0));
    let handle = r.get_or_create("p");
    assert!(handle.lock().unwrap().try_acquire(2.0));
    assert!(
        !r.try_acquire("p", 1.0),
        "the handle shares state with the registry"
    );

    let a = r.get_or_create("fresh");
    let b = r.get_or_create("fresh");
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    assert!(
        a.lock().unwrap().try_acquire(100.0),
        "default limiter has a burst of 100"
    );
    assert!(!r.try_acquire("fresh", 1.0));
}

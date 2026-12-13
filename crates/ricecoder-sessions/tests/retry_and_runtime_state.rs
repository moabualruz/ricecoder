//! Retry delay computation and per-session runtime status tracking.

use std::{collections::HashMap, time::Duration};

use ricecoder_sessions::{
    RetryPolicy, RetryableError, RuntimeStateEvent, RuntimeStateManager, RuntimeStatus,
    SessionError,
};

fn err_with(headers: &[(&str, &str)]) -> RetryableError {
    RetryableError {
        message: "rate limited".into(),
        response_headers: Some(
            headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<HashMap<_, _>>(),
        ),
        is_retryable: true,
    }
}

#[test]
fn default_policy_values() {
    let p = RetryPolicy::default();
    assert_eq!(p.initial_delay_ms, 2000);
    assert_eq!(p.backoff_factor, 2.0);
    assert_eq!(p.max_delay_no_headers_ms, 30_000);
}

#[test]
fn backoff_doubles_and_is_capped_without_headers() {
    let p = RetryPolicy::default();
    let ms: Vec<u128> = (1..=6)
        .map(|a| p.calculate_delay(a, None).as_millis())
        .collect();
    assert_eq!(ms, vec![2000, 4000, 8000, 16000, 30000, 30000]);
    let no_headers = RetryableError {
        message: "x".into(),
        response_headers: None,
        is_retryable: true,
    };
    assert_eq!(p.calculate_delay(2, Some(&no_headers)).as_millis(), 4000);
}

#[test]
fn custom_policy_scales_the_curve() {
    let p = RetryPolicy {
        initial_delay_ms: 100,
        backoff_factor: 3.0,
        max_delay_no_headers_ms: 1_000,
    };
    assert_eq!(p.calculate_delay(1, None), Duration::from_millis(100));
    assert_eq!(p.calculate_delay(2, None), Duration::from_millis(300));
    assert_eq!(p.calculate_delay(3, None), Duration::from_millis(900));
    assert_eq!(p.calculate_delay(4, None), Duration::from_millis(1000));
}

#[test]
fn retry_after_ms_wins_over_every_other_header() {
    let p = RetryPolicy::default();
    let e = err_with(&[("retry-after-ms", "1500"), ("retry-after", "9")]);
    assert_eq!(p.calculate_delay(3, Some(&e)), Duration::from_millis(1500));
}

#[test]
fn retry_after_accepts_fractional_seconds() {
    let p = RetryPolicy::default();
    let e = err_with(&[("retry-after", "2.5")]);
    assert_eq!(p.calculate_delay(1, Some(&e)), Duration::from_millis(2500));
}

#[test]
fn retry_after_accepts_http_dates_in_the_future() {
    let p = RetryPolicy::default();
    let when = std::time::SystemTime::now() + Duration::from_secs(120);
    let e = err_with(&[("retry-after", &httpdate::fmt_http_date(when))]);
    let d = p.calculate_delay(1, Some(&e));
    assert!(
        d > Duration::from_secs(100) && d <= Duration::from_secs(120),
        "{d:?}"
    );
}

#[test]
fn unusable_retry_headers_fall_back_to_uncapped_backoff() {
    let p = RetryPolicy::default();
    let past = std::time::SystemTime::now() - Duration::from_secs(3600);
    for value in ["garbage".to_string(), httpdate::fmt_http_date(past)] {
        let e = err_with(&[("retry-after", &value)]);
        assert_eq!(p.calculate_delay(1, Some(&e)), Duration::from_millis(2000));
    }
    let e = err_with(&[("x-other", "1")]);
    assert_eq!(
        p.calculate_delay(10, Some(&e)),
        Duration::from_millis(2000 * 512),
        "headers present: the no-header cap does not apply"
    );
    let e = err_with(&[("retry-after-ms", "soon")]);
    assert_eq!(p.calculate_delay(2, Some(&e)), Duration::from_millis(4000));
}

#[test]
fn retryable_messages_get_user_facing_labels() {
    let p = RetryPolicy::default();
    for (msg, label) in [
        ("The server is OVERLOADED", "Provider is overloaded"),
        ("Too Many Requests", "Rate Limited"),
        ("error: rate_limit_exceeded", "Rate Limited"),
        ("you were rate limited", "Rate Limited"),
        ("quota exhausted", "Provider is overloaded"),
        ("service unavailable", "Provider is overloaded"),
        ("server_error occurred", "Provider Server Error"),
        ("no_kv_space left", "Provider Server Error"),
    ] {
        assert_eq!(p.is_retryable(msg).as_deref(), Some(label), "{msg}");
    }
    assert_eq!(p.is_retryable("invalid api key"), None);
}

#[test]
fn retry_status_uses_the_label_the_delay_and_a_future_timestamp() {
    let p = RetryPolicy::default();
    let before = chrono::Utc::now().timestamp_millis();
    let e = err_with(&[("retry-after-ms", "5000")]);
    match p.create_retry_status(3, Some(&e)).unwrap() {
        RuntimeStatus::Retry {
            attempt,
            message,
            next,
        } => {
            assert_eq!(attempt, 3);
            assert_eq!(message, "Rate Limited");
            assert!(next >= before + 5000 && next < before + 15_000, "{next}");
        }
        other => panic!("{other:?}"),
    }
    match p.create_retry_status(1, None).unwrap() {
        RuntimeStatus::Retry { message, .. } => assert_eq!(message, "Retrying request"),
        other => panic!("{other:?}"),
    }
    let unmatched = RetryableError {
        message: "weird".into(),
        response_headers: None,
        is_retryable: true,
    };
    match p.create_retry_status(1, Some(&unmatched)).unwrap() {
        RuntimeStatus::Retry { message, .. } => assert_eq!(message, "Retrying request"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn sleep_waits_for_the_computed_delay_on_a_paused_clock() {
    tokio::time::pause();
    let p = RetryPolicy::default();
    let e = err_with(&[("retry-after-ms", "250")]);
    let start = tokio::time::Instant::now();
    p.sleep(1, Some(&e)).await;
    let elapsed = start.elapsed();
    assert!(
        elapsed >= Duration::from_millis(250) && elapsed < Duration::from_millis(300),
        "{elapsed:?}"
    );
}

// ---------- RuntimeStateManager ----------

#[test]
fn sessions_default_to_idle_and_track_busy_and_retry() {
    let m = RuntimeStateManager::default();
    assert!(m.is_idle("s"));
    assert_eq!(m.get("s"), RuntimeStatus::Idle);
    assert!(m.assert_not_busy("s").is_ok());

    m.set("s", RuntimeStatus::Busy);
    assert!(m.is_busy("s") && !m.is_idle("s") && !m.is_retrying("s"));
    assert!(matches!(
        m.assert_not_busy("s"),
        Err(SessionError::SessionBusy(id)) if id == "s"
    ));

    m.set(
        "s",
        RuntimeStatus::Retry {
            attempt: 2,
            message: "m".into(),
            next: 5,
        },
    );
    assert!(m.is_retrying("s") && !m.is_busy("s"));
    assert!(m.assert_not_busy("s").is_ok());
}

#[test]
fn going_idle_drops_the_entry_and_clear_resets_everything() {
    let m = RuntimeStateManager::new();
    m.set("a", RuntimeStatus::Busy);
    m.set("b", RuntimeStatus::Busy);
    assert_eq!(m.list_active().len(), 2);
    m.set("a", RuntimeStatus::Idle);
    let active = m.list_active();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0], ("b".to_string(), RuntimeStatus::Busy));
    m.clear();
    assert!(m.list_active().is_empty());
    assert!(m.is_idle("b"));
}

#[test]
fn clones_share_the_same_state() {
    let m = RuntimeStateManager::new();
    let twin = m.clone();
    m.set("s", RuntimeStatus::Busy);
    assert!(twin.is_busy("s"));
}

#[tokio::test]
async fn status_changes_are_broadcast_to_subscribers() {
    let (tx, mut rx) = tokio::sync::broadcast::channel::<RuntimeStateEvent>(8);
    let m = RuntimeStateManager::with_events(tx);
    m.set("s", RuntimeStatus::Busy);
    m.set("s", RuntimeStatus::Idle);
    let first = rx.recv().await.unwrap();
    assert_eq!(first.session_id, "s");
    assert_eq!(first.status, RuntimeStatus::Busy);
    let second = rx.recv().await.unwrap();
    assert_eq!(second.status, RuntimeStatus::Idle);
    assert!(second.timestamp >= first.timestamp);
}

#[test]
fn setting_status_without_subscribers_is_fine() {
    let (tx, rx) = tokio::sync::broadcast::channel::<RuntimeStateEvent>(1);
    drop(rx);
    let m = RuntimeStateManager::with_events(tx);
    m.set("s", RuntimeStatus::Busy);
    assert!(m.is_busy("s"));
}

#[test]
fn runtime_status_serializes_with_a_type_tag() {
    assert_eq!(
        serde_json::to_value(RuntimeStatus::Idle).unwrap(),
        serde_json::json!({"type": "idle"})
    );
    let v = serde_json::to_value(RuntimeStatus::Retry {
        attempt: 1,
        message: "m".into(),
        next: 9,
    })
    .unwrap();
    assert_eq!(v["type"], "retry");
    assert_eq!(v["next"], 9);
    let back: RuntimeStatus = serde_json::from_value(serde_json::json!({"type": "busy"})).unwrap();
    assert_eq!(back, RuntimeStatus::Busy);
}

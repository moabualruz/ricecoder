//! Regression tests for defects found while testing `RetryPolicy`.

use std::{collections::HashMap, time::Duration};

use ricecoder_sessions::{RetryPolicy, RetryableError};

fn err_with(header: &str, value: &str) -> RetryableError {
    let mut h = HashMap::new();
    h.insert(header.to_string(), value.to_string());
    RetryableError {
        message: "rate limited".into(),
        response_headers: Some(h),
        is_retryable: true,
    }
}

#[test]
fn hostile_retry_after_values_never_panic() {
    let p = RetryPolicy::default();
    for value in ["-5", "NaN", "inf", "1e300"] {
        let d = p.calculate_delay(1, Some(&err_with("retry-after", value)));
        assert!(d <= Duration::from_secs(u32::MAX as u64), "{value}: {d:?}");
    }
}

#[test]
fn attempt_zero_is_treated_like_the_first_attempt() {
    let p = RetryPolicy::default();
    assert_eq!(p.calculate_delay(0, None), p.calculate_delay(1, None));
}

#[test]
fn enormous_retry_after_ms_does_not_panic_when_building_a_status() {
    let p = RetryPolicy::default();
    let e = err_with("retry-after-ms", "18446744073709551615");
    assert!(p.create_retry_status(1, Some(&e)).is_ok());
}

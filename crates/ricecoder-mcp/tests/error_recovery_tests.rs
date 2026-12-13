use std::{cell::Cell, rc::Rc, time::Duration};

use ricecoder_mcp::{
    determine_recovery_strategy, error::Error, BackoffConfig, GracefulDegradationHandler,
    RecoveryStrategy, RetryHandler,
};

fn instant(retries: u32) -> RetryHandler {
    RetryHandler::with_config(
        BackoffConfig::new()
            .with_initial_delay(0)
            .with_max_retries(retries),
    )
}

#[test]
fn backoff_grows_geometrically_and_caps() {
    let c = BackoffConfig::default()
        .with_initial_delay(100)
        .with_multiplier(2.0)
        .with_max_delay(500);
    assert_eq!(c.calculate_delay(0), Duration::from_millis(100));
    assert_eq!(c.calculate_delay(1), Duration::from_millis(200));
    assert_eq!(c.calculate_delay(2), Duration::from_millis(400));
    assert_eq!(c.calculate_delay(3), Duration::from_millis(500));
    assert_eq!(c.calculate_delay(30), Duration::from_millis(500));
}

#[test]
fn strategy_selection_by_error_kind() {
    use RecoveryStrategy::*;
    let s = || "x".to_string();
    let cases = [
        (Error::TimeoutError(1), Retry),
        (Error::ConnectionError(s()), Retry),
        (Error::ServerDisconnected(s()), Retry),
        (Error::ExecutionInterrupted, Retry),
        (Error::ServerError(s()), Retry),
        (Error::ToolNotFound(s()), Fail),
        (Error::PermissionDenied(s()), Fail),
        (Error::NamingConflict(s()), Fail),
        (Error::MultipleNamingConflicts(s()), Fail),
        (Error::ValidationError(s()), Fail),
        (Error::ParameterValidationError(s()), Fail),
        (Error::OutputValidationError(s()), Fail),
        (Error::InvalidToolParameters(s()), Fail),
        (Error::InvalidToolOutput(s()), Fail),
        (Error::ConfigError(s()), Fallback),
        (Error::ConfigValidationError(s()), Fallback),
        (Error::StorageError(s()), Fallback),
        (Error::InternalError(s()), GracefulDegradation),
        (Error::ExecutionError(s()), GracefulDegradation),
    ];
    for (err, expected) in cases {
        assert_eq!(determine_recovery_strategy(&err), expected, "{err}");
    }
}

#[tokio::test]
async fn retry_succeeds_after_transient_failures() {
    let calls = Rc::new(Cell::new(0u32));
    let c = calls.clone();
    let out = instant(5)
        .execute_with_retry("op", move || {
            let c = c.clone();
            Box::pin(async move {
                c.set(c.get() + 1);
                if c.get() < 3 {
                    Err(Error::ConnectionError("flaky".into()))
                } else {
                    Ok(c.get())
                }
            })
        })
        .await
        .unwrap();
    assert_eq!(out, 3);
    assert_eq!(calls.get(), 3);
}

#[tokio::test]
async fn retry_gives_up_after_max_retries() {
    let calls = Rc::new(Cell::new(0u32));
    let c = calls.clone();
    let err = RetryHandler::new_for_test(2)
        .execute_with_retry::<_, ()>("op", move || {
            let c = c.clone();
            Box::pin(async move {
                c.set(c.get() + 1);
                Err(Error::TimeoutError(1))
            })
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::MaxRetriesExceeded(m) if m.contains("failed after 2 retries")));
    assert_eq!(calls.get(), 3);
}

trait TestCtor {
    fn new_for_test(retries: u32) -> RetryHandler;
}
impl TestCtor for RetryHandler {
    fn new_for_test(retries: u32) -> RetryHandler {
        instant(retries)
    }
}

#[tokio::test]
async fn retry_does_not_repeat_permanent_errors() {
    let calls = Rc::new(Cell::new(0u32));
    let c = calls.clone();
    let err = RetryHandler::default()
        .execute_with_retry::<_, ()>("op", move || {
            let c = c.clone();
            Box::pin(async move {
                c.set(c.get() + 1);
                Err(Error::ToolNotFound("t".into()))
            })
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ToolNotFound(_)));
    assert_eq!(calls.get(), 1);
}

#[tokio::test]
async fn retry_with_timeout_handles_success_errors_and_timeouts() {
    // success on first try
    let ok = instant(1)
        .execute_with_retry_and_timeout("op", 1000, || Box::pin(async { Ok::<_, Error>(7) }))
        .await
        .unwrap();
    assert_eq!(ok, 7);

    // recovers after a transient failure
    let calls = Rc::new(Cell::new(0u32));
    let c = calls.clone();
    let v = instant(3)
        .execute_with_retry_and_timeout("op", 1000, move || {
            let c = c.clone();
            Box::pin(async move {
                c.set(c.get() + 1);
                if c.get() == 1 {
                    Err(Error::ServerDisconnected("s".into()))
                } else {
                    Ok("done")
                }
            })
        })
        .await
        .unwrap();
    assert_eq!(v, "done");
    assert_eq!(calls.get(), 2);

    // permanent errors short-circuit
    let err = instant(3)
        .execute_with_retry_and_timeout::<_, ()>("op", 1000, || {
            Box::pin(async { Err(Error::PermissionDenied("t".into())) })
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::PermissionDenied(_)));

    // recoverable errors exhaust retries
    let err = instant(1)
        .execute_with_retry_and_timeout::<_, ()>("op", 1000, || {
            Box::pin(async { Err(Error::ConnectionError("down".into())) })
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::MaxRetriesExceeded(_)));

    // a hanging operation times out, retries, then reports the timeout
    let calls = Rc::new(Cell::new(0u32));
    let c = calls.clone();
    let err = instant(2)
        .execute_with_retry_and_timeout::<_, ()>("op", 5, move || {
            let c = c.clone();
            Box::pin(async move {
                c.set(c.get() + 1);
                std::future::pending::<Result<(), Error>>().await
            })
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::TimeoutError(5)));
    assert_eq!(calls.get(), 3);
}

#[test]
fn degradation_handler_tracks_availability() {
    let mut h = GracefulDegradationHandler::default();
    assert!(!h.has_available_resources());
    assert_eq!(h.availability_percentage(), 0.0);
    h.mark_available("a".into());
    h.mark_available("b".into());
    h.mark_unavailable("c".into());
    h.mark_unavailable("d".into());
    assert!(h.has_available_resources());
    assert_eq!(h.get_available_resources(), ["a", "b"]);
    assert_eq!(h.get_unavailable_resources(), ["c", "d"]);
    assert_eq!(h.availability_percentage(), 50.0);
    // a resource moves between sets
    h.mark_unavailable("a".into());
    assert_eq!(h.get_available_resources(), ["b"]);
    h.mark_available("c".into());
    assert_eq!(h.get_unavailable_resources(), ["d", "a"]);
    assert_eq!(h.get_available_resources(), ["b", "c"]);
    let cloned = h.clone();
    assert_eq!(cloned.availability_percentage(), 50.0);
}

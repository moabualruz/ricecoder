//! Regression tests for defects found while testing `SessionRouter`.

use ricecoder_sessions::{SessionContext, SessionMode, SessionRouter};

#[test]
fn deleting_a_session_also_drops_its_token_tracker() {
    let mut r = SessionRouter::new();
    let s = r
        .create_session(
            "a".into(),
            SessionContext::new("p".into(), "m".into(), SessionMode::Chat),
        )
        .unwrap();
    r.route_to_session(&s.id, "hello").unwrap();
    r.delete_session(&s.id).unwrap();
    assert!(
        r.get_session_token_usage(&s.id).is_err(),
        "usage of a deleted session must not stay reachable"
    );
}

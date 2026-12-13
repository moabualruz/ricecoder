//! Error message formats and conversions of `SessionError`.

use base64::Engine;
use ricecoder_sessions::SessionError;

#[test]
fn display_messages_name_the_failure() {
    let cases = [
        (SessionError::NotFound("a".into()), "Session not found: a"),
        (
            SessionError::AlreadyExists("a".into()),
            "Session already exists: a",
        ),
        (SessionError::Invalid("a".into()), "Invalid session: a"),
        (
            SessionError::LimitReached { max: 3 },
            "Session limit reached: maximum 3 sessions allowed",
        ),
        (SessionError::StorageError("a".into()), "Storage error: a"),
        (
            SessionError::ConfigError("a".into()),
            "Configuration error: a",
        ),
        (
            SessionError::ShareNotFound("a".into()),
            "Share not found: a",
        ),
        (SessionError::ShareExpired("a".into()), "Share expired: a"),
        (
            SessionError::PermissionDenied("a".into()),
            "Permission denied: a",
        ),
        (
            SessionError::AgentError("a".into()),
            "Background agent error: a",
        ),
        (
            SessionError::TokenEstimation("a".into()),
            "Token estimation error: a",
        ),
        (SessionError::SessionBusy("a".into()), "Session is busy: a"),
        (
            SessionError::LockError("a".into()),
            "Lock acquisition failed: a",
        ),
        (
            SessionError::CorruptedFile("a".into()),
            "File corruption detected: a",
        ),
        (
            SessionError::SnapshotFailed("a".into()),
            "Snapshot operation failed: a",
        ),
        (SessionError::SnapshotDisabled, "Snapshots are disabled"),
    ];
    for (err, text) in cases {
        assert_eq!(err.to_string(), text);
    }
}

#[test]
fn io_and_json_errors_convert_with_their_prefix() {
    let io: SessionError = std::io::Error::new(std::io::ErrorKind::NotFound, "gone").into();
    assert!(matches!(&io, SessionError::IoError(_)));
    assert_eq!(io.to_string(), "IO error: gone");

    let json: SessionError = serde_json::from_str::<serde_json::Value>("{")
        .unwrap_err()
        .into();
    assert!(matches!(&json, SessionError::JsonError(_)));
    assert!(json.to_string().starts_with("JSON error: "));
}

#[test]
fn base64_errors_become_invalid_session_errors() {
    let bad = base64::engine::general_purpose::STANDARD
        .decode("not base64!!")
        .unwrap_err();
    let err: SessionError = bad.into();
    assert!(matches!(&err, SessionError::Invalid(m) if m.contains("Base64 decode error")));
}

#[test]
fn security_errors_become_storage_errors() {
    let sec = ricecoder_security::SecurityError::Validation {
        message: "bad".into(),
    };
    let err: SessionError = sec.into();
    assert!(matches!(&err, SessionError::StorageError(m) if m.contains("Security error")));
}

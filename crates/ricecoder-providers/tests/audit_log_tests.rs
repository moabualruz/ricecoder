//! AuditLogger writes one JSON object per line.

use std::sync::Arc;

use ricecoder_providers::{AuditEventType, AuditLogEntry, AuditLogger};
use serde_json::Value;

fn lines(path: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn entry_serializes_all_fields() {
    let e = AuditLogEntry::new(
        AuditEventType::FileModified,
        "files",
        "alice",
        "/tmp/x",
        "ok",
        "details here",
    );
    let v: Value = serde_json::from_str(&e.to_json().unwrap()).unwrap();
    assert_eq!(v["event_type"], "FileModified");
    assert_eq!(v["component"], "files");
    assert_eq!(v["actor"], "alice");
    assert_eq!(v["resource"], "/tmp/x");
    assert_eq!(v["result"], "ok");
    assert_eq!(v["details"], "details here");
    assert!(chrono::DateTime::parse_from_rfc3339(v["timestamp"].as_str().unwrap()).is_ok());
    let back: AuditLogEntry = serde_json::from_value(v).unwrap();
    assert_eq!(back.event_type, AuditEventType::FileModified);
}

#[test]
fn helper_methods_log_expected_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.log");
    let log = AuditLogger::new(path.clone());
    log.log_api_key_access("openai", "svc", "success").unwrap();
    log.log_api_key_rotation("openai", "svc", "success")
        .unwrap();
    log.log_authentication_attempt("anthropic", "svc", "failure", "bad credentials")
        .unwrap();
    log.log_authorization_decision("/secret", "bob", true, "role admin")
        .unwrap();
    log.log_authorization_decision("/secret", "eve", false, "no role")
        .unwrap();
    log.log_rate_limit_exceeded("google", "svc", "429 burst")
        .unwrap();
    log.log_security_error("providers", "svc", "keystore", "tamper detected")
        .unwrap();

    let got = lines(&path);
    assert_eq!(got.len(), 7);
    let kinds: Vec<_> = got
        .iter()
        .map(|v| v["event_type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "ApiKeyAccessed",
            "ApiKeyRotated",
            "AuthenticationAttempt",
            "AuthorizationDecision",
            "AuthorizationDecision",
            "RateLimitExceeded",
            "SecurityError"
        ]
    );
    assert_eq!(got[0]["resource"], "openai");
    assert_eq!(got[0]["details"], "API key accessed");
    assert_eq!(got[1]["details"], "API key rotated");
    assert_eq!(
        (got[2]["result"].as_str(), got[2]["details"].as_str()),
        (Some("failure"), Some("bad credentials"))
    );
    assert_eq!(
        (got[3]["result"].as_str(), got[3]["component"].as_str()),
        (Some("allowed"), Some("permissions"))
    );
    assert_eq!(got[4]["result"], "denied");
    assert_eq!(got[5]["result"], "rate_limit_exceeded");
    assert_eq!(got[6]["result"], "error");
    assert_eq!(got[6]["details"], "tamper detected");
}

#[test]
fn log_appends_across_loggers_and_reports_io_errors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.log");
    AuditLogger::new(path.clone())
        .log_api_key_access("p", "a", "ok")
        .unwrap();
    AuditLogger::new(path.clone())
        .log_api_key_access("p", "b", "ok")
        .unwrap();
    assert_eq!(lines(&path).len(), 2);

    let missing_dir = dir.path().join("no/such/dir/audit.log");
    assert!(AuditLogger::new(missing_dir)
        .log_api_key_access("p", "a", "ok")
        .is_err());
}

#[test]
fn concurrent_writers_never_interleave_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.log");
    let log = Arc::new(AuditLogger::new(path.clone()));
    let handles: Vec<_> = (0..8)
        .map(|t| {
            let log = log.clone();
            std::thread::spawn(move || {
                for i in 0..10 {
                    log.log_api_key_access("p", &format!("t{t}"), &format!("n{i}"))
                        .unwrap();
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(lines(&path).len(), 80);
}

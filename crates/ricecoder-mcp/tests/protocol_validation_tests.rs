#![allow(dead_code)]
mod common;

use std::sync::Arc;

use common::{all_records, audit_pair};
use ricecoder_mcp::{
    error::Error,
    transport::{MCPError, MCPErrorData, MCPMessage, MCPNotification, MCPRequest, MCPResponse},
    MCPAuditLogger, MCPComplianceChecker, MCPErrorHandler, MCPProtocolValidator,
};
use serde_json::json;

fn req(id: &str, method: &str, params: serde_json::Value) -> MCPRequest {
    MCPRequest {
        id: id.into(),
        method: method.into(),
        params,
    }
}

fn err_msg(
    code: i32,
    message: &str,
    id: Option<&str>,
    data: Option<serde_json::Value>,
) -> MCPError {
    MCPError {
        id: id.map(String::from),
        error: MCPErrorData {
            code,
            message: message.into(),
            data,
        },
    }
}

fn validation_text(r: ricecoder_mcp::Result<()>) -> String {
    match r {
        Err(Error::ValidationError(m)) => m,
        other => panic!("expected validation error, got {other:?}"),
    }
}

fn nested(depth: usize) -> serde_json::Value {
    let mut v = json!(1);
    for _ in 0..depth {
        v = json!([v]);
    }
    v
}

#[test]
fn request_validation_rules() {
    let v = MCPProtocolValidator::new().unwrap();
    assert!(v
        .validate_request(&req("id-1.a_b", "tools.call", json!({})))
        .is_ok());
    assert!(
        validation_text(v.validate_request(&req("", "m", json!({}))))
            .contains("ID cannot be empty")
    );
    assert!(
        validation_text(v.validate_request(&req(&"a".repeat(257), "m", json!({}))))
            .contains("too long")
    );
    assert!(
        validation_text(v.validate_request(&req("bad id", "m", json!({}))))
            .contains("Invalid request ID")
    );
    assert!(
        validation_text(v.validate_request(&req("1", "", json!({}))))
            .contains("Method name cannot be empty")
    );
    assert!(
        validation_text(v.validate_request(&req("1", &"m".repeat(257), json!({}))))
            .contains("Method name too long")
    );
    assert!(
        validation_text(v.validate_request(&req("1", "9starts-digit", json!({}))))
            .contains("Invalid method name")
    );
}

#[test]
fn nesting_depth_is_bounded() {
    let v = MCPProtocolValidator::default();
    assert!(v.validate_request(&req("1", "m", nested(32))).is_ok());
    let text = validation_text(v.validate_request(&req("1", "m", nested(40))));
    assert!(text.contains("too much nesting"));
    assert!(text.contains("request parameters"));
}

#[test]
fn response_validation_rules() {
    let v = MCPProtocolValidator::new().unwrap();
    let ok = |id: &str| MCPResponse {
        id: id.into(),
        result: json!({"a": [1, 2]}),
    };
    assert!(v.validate_response(&ok("r1")).is_ok());
    assert!(validation_text(v.validate_response(&ok(""))).contains("Response ID cannot be empty"));
    assert!(validation_text(v.validate_response(&ok(&"x".repeat(300)))).contains("too long"));
    assert!(validation_text(v.validate_response(&ok("a b"))).contains("Invalid response ID"));
    let deep = MCPResponse {
        id: "r".into(),
        result: nested(50),
    };
    assert!(validation_text(v.validate_response(&deep)).contains("response result"));
}

#[test]
fn notification_validation_rules() {
    let v = MCPProtocolValidator::new().unwrap();
    let n = |m: &str, p: serde_json::Value| MCPNotification {
        method: m.into(),
        params: p,
    };
    assert!(v.validate_notification(&n("progress", json!(null))).is_ok());
    assert!(validation_text(v.validate_notification(&n("", json!({})))).contains("cannot be empty"));
    assert!(
        validation_text(v.validate_notification(&n(&"n".repeat(300), json!({}))))
            .contains("too long")
    );
    assert!(
        validation_text(v.validate_notification(&n("bad method", json!({}))))
            .contains("Invalid notification method")
    );
    assert!(
        validation_text(v.validate_notification(&n("ok", nested(40))))
            .contains("notification parameters")
    );
}

#[test]
fn error_validation_rules() {
    let v = MCPProtocolValidator::new().unwrap();
    assert!(v
        .validate_error(&err_msg(-32000, "boom", Some("e1"), Some(json!({"x": 1}))))
        .is_ok());
    assert!(v
        .validate_error(&err_msg(-32000, "boom", None, None))
        .is_ok());
    assert!(
        validation_text(v.validate_error(&err_msg(1, "m", Some(""), None)))
            .contains("Error ID cannot be empty")
    );
    assert!(
        validation_text(v.validate_error(&err_msg(1, "m", Some(&"i".repeat(300)), None)))
            .contains("too long")
    );
    assert!(
        validation_text(v.validate_error(&err_msg(1, "m", Some("a b"), None)))
            .contains("Invalid error ID")
    );
    assert!(
        validation_text(v.validate_error(&err_msg(1, "", None, None)))
            .contains("message cannot be empty")
    );
    assert!(
        validation_text(v.validate_error(&err_msg(1, &"m".repeat(2000), None, None)))
            .contains("message too long")
    );
    assert!(
        validation_text(v.validate_error(&err_msg(1, "m", None, Some(nested(40)))))
            .contains("error data")
    );
}

#[test]
fn version_negotiation_picks_first_supported_client_version() {
    let v = MCPProtocolValidator::new().unwrap();
    assert_eq!(v.get_supported_versions(), ["2025-06-18"]);
    assert!(v.is_version_supported("2025-06-18"));
    assert!(!v.is_version_supported("1999-01-01"));
    let picked = v
        .negotiate_version(&["1999-01-01".into(), "2025-06-18".into()])
        .unwrap();
    assert_eq!(picked, "2025-06-18");
    let text = validation_text(v.negotiate_version(&["1999-01-01".into()]).map(|_| ()));
    assert!(text.contains("No compatible protocol version"));
}

#[tokio::test]
async fn validate_message_dispatches_and_audits_each_variant() {
    let (logger, storage) = audit_pair();
    let v = MCPProtocolValidator::with_audit_logger(Arc::new(MCPAuditLogger::new(logger))).unwrap();
    v.validate_message(&MCPMessage::Request(req("1", "m", json!({}))))
        .await
        .unwrap();
    v.validate_message(&MCPMessage::Response(MCPResponse {
        id: "1".into(),
        result: json!(1),
    }))
    .await
    .unwrap();
    v.validate_message(&MCPMessage::Notification(MCPNotification {
        method: "n".into(),
        params: json!({}),
    }))
    .await
    .unwrap();
    assert!(v
        .validate_message(&MCPMessage::Error(err_msg(1, "", None, None)))
        .await
        .is_err());
    let recs = all_records(&storage).await;
    let kinds: Vec<_> = recs
        .iter()
        .map(|r| r.metadata["message_type"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(kinds, ["request", "response", "notification", "error"]);
    assert_eq!(recs[0].action, "protocol_validation_passed");
    assert_eq!(recs[3].action, "protocol_validation_failed");
    assert!(recs[3].metadata["error_details"]
        .as_str()
        .unwrap()
        .contains("message cannot be empty"));
}

#[test]
fn error_handler_maps_codes_to_error_variants() {
    let h = MCPErrorHandler::default();
    let map = |code: i32| h.handle_error(&err_msg(code, "m", None, None));
    assert!(matches!(map(-32700), Error::ValidationError(s) if s == "Parse error: m"));
    assert!(matches!(map(-32600), Error::ValidationError(s) if s == "Invalid request: m"));
    assert!(matches!(map(-32601), Error::ToolNotFound(s) if s == "m"));
    assert!(matches!(map(-32001), Error::ToolNotFound(s) if s == "m"));
    assert!(matches!(map(-32602), Error::ParameterValidationError(s) if s == "Invalid params: m"));
    assert!(
        matches!(map(-32004), Error::ParameterValidationError(s) if s.contains("Invalid tool parameters"))
    );
    assert!(matches!(map(-32603), Error::ExecutionError(s) if s == "Internal error: m"));
    assert!(matches!(map(-32002), Error::ExecutionError(s) if s.contains("Tool execution failed")));
    assert!(matches!(map(-32005), Error::ExecutionError(s) if s.contains("Audit logging failure")));
    assert!(matches!(map(-32008), Error::ExecutionError(s) if s.contains("Rate limit")));
    assert!(matches!(map(-32000), Error::ServerError(s) if s == "Server error: m"));
    assert!(matches!(map(-32009), Error::ServerError(s) if s.contains("Enterprise feature")));
    assert!(matches!(map(-32003), Error::PermissionDenied(s) if s == "m"));
    assert!(matches!(map(-32007), Error::PermissionDenied(s) if s.contains("Security policy")));
    assert!(matches!(map(-32006), Error::ConnectionError(s) if s.contains("pool exhausted")));
    assert!(
        matches!(map(-32010), Error::ValidationError(s) if s.contains("Compliance check failed"))
    );
    assert!(matches!(map(42), Error::ServerError(s) if s == "MCP error 42: m"));
}

#[test]
fn error_responses_carry_code_message_and_request_id() {
    let h = MCPErrorHandler::new();
    let code_of = |e: Error| match h.create_error_response(Some("r1".into()), &e) {
        MCPMessage::Error(m) => {
            assert_eq!(m.id.as_deref(), Some("r1"));
            (m.error.code, m.error.message)
        }
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(code_of(Error::ValidationError("v".into())).0, -32600);
    assert_eq!(
        code_of(Error::ToolNotFound("t".into())),
        (-32001, "Tool not found: t".into())
    );
    assert_eq!(
        code_of(Error::ParameterValidationError("p".into())).0,
        -32004
    );
    assert_eq!(code_of(Error::PermissionDenied("t".into())).0, -32003);
    assert_eq!(code_of(Error::ExecutionError("e".into())).0, -32002);
    assert_eq!(
        code_of(Error::TimeoutError(7)),
        (-32000, "Timeout after 7ms".into())
    );
    assert_eq!(
        code_of(Error::ServerError("s".into())),
        (-32000, "s".into())
    );
    assert_eq!(
        code_of(Error::ConnectionError("c".into())).1,
        "Connection error: c"
    );
    assert_eq!(code_of(Error::ConfigError("x".into())).0, -32603);
    assert!(matches!(
        h.create_error_response(None, &Error::ServerError("s".into())),
        MCPMessage::Error(MCPError { id: None, .. })
    ));
}

#[test]
fn error_code_descriptions_and_classification() {
    let h = MCPErrorHandler::new();
    assert_eq!(h.get_error_description(-32601), Some("Method not found"));
    assert_eq!(
        h.get_error_description(-32010),
        Some("Compliance check failed")
    );
    assert_eq!(h.get_error_description(5), None);
    assert!(h.is_client_error(-32600));
    assert!(!h.is_client_error(-32700));
    assert!(h.is_server_error(-32603));
    assert!(!h.is_server_error(0));
}

#[tokio::test]
async fn compliance_checker_rejects_reserved_prefixes_and_oversized_messages() {
    let c = MCPComplianceChecker::default();
    let ok = MCPMessage::Request(req("1", "tools.call", json!({})));
    c.check_compliance(&ok).await.unwrap();
    c.validate_and_handle(&ok).await.unwrap();
    for method in ["mcp.internal", "rpc.discover"] {
        let m = MCPMessage::Request(req("1", method, json!({})));
        assert!(validation_text(c.check_compliance(&m).await).contains("reserved prefix"));
        let n = MCPMessage::Notification(MCPNotification {
            method: method.into(),
            params: json!({}),
        });
        assert!(c.validate_and_handle(&n).await.is_err());
    }
    // responses are never subject to method checks
    let r = MCPMessage::Response(MCPResponse {
        id: "1".into(),
        result: json!({}),
    });
    c.check_compliance(&r).await.unwrap();
    let big = MCPMessage::Request(req("1", "m", json!({"blob": "x".repeat(1024 * 1024 + 1)})));
    assert!(validation_text(c.check_compliance(&big).await).contains("Message too large"));
}

#[tokio::test]
async fn compliance_checker_with_audit_logger_records_validation() {
    let (logger, storage) = audit_pair();
    let c = MCPComplianceChecker::with_audit_logger(Arc::new(MCPAuditLogger::new(logger)));
    c.check_compliance(&MCPMessage::Request(req("1", "m", json!({}))))
        .await
        .unwrap();
    assert_eq!(all_records(&storage).await.len(), 1);
}

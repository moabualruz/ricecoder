#![allow(dead_code)]
mod common;

use common::{all_records, audit_pair, server_config};
use ricecoder_mcp::{error::ToolError, tool_execution::ToolExecutionResult, MCPAuditLogger};
use ricecoder_security::audit::AuditEventType;
use serde_json::json;

fn exec(success: bool) -> ToolExecutionResult {
    ToolExecutionResult {
        tool_name: "t".into(),
        success,
        result: if success {
            Some(json!({"ok": true}))
        } else {
            None
        },
        error: if success {
            None
        } else {
            Some(ToolError::new(
                "t".into(),
                "kaboom".into(),
                "Execution".into(),
            ))
        },
        execution_time_ms: 42,
        timestamp: std::time::SystemTime::now(),
        metadata: Default::default(),
    }
}

fn u() -> Option<String> {
    Some("alice".into())
}
fn s() -> Option<String> {
    Some("sess-1".into())
}

#[tokio::test]
async fn server_lifecycle_events_are_recorded_with_expected_shape() {
    let (logger, storage) = audit_pair();
    let audit = MCPAuditLogger::new(logger);
    let mut cfg = server_config("srv");
    cfg.enabled_tools.insert("a".into());
    audit.log_server_registration(&cfg, u(), s()).await.unwrap();
    audit
        .log_server_unregistration("srv", u(), s())
        .await
        .unwrap();
    audit
        .log_server_connection("srv", true, None, u(), s())
        .await
        .unwrap();
    audit
        .log_server_connection("srv", false, Some("refused".into()), u(), s())
        .await
        .unwrap();
    audit
        .log_server_disconnection("srv", "shutdown", u(), s())
        .await
        .unwrap();

    let recs = all_records(&storage).await;
    let actions: Vec<&str> = recs.iter().map(|r| r.action.as_str()).collect();
    assert_eq!(
        actions,
        [
            "server_register",
            "server_unregister",
            "server_connect",
            "server_connect_failed",
            "server_disconnect"
        ]
    );
    assert!(recs.iter().all(|r| r.resource == "mcp_server:srv"));
    assert!(recs.iter().all(|r| r.user_id.as_deref() == Some("alice")));
    assert!(recs
        .iter()
        .all(|r| r.session_id.as_deref() == Some("sess-1")));
    assert_eq!(recs[0].metadata["server_name"], "srv-name");
    assert_eq!(recs[0].metadata["enabled_tools_count"], 1);
    assert_eq!(recs[0].metadata["transport_type"], "HTTP");
    assert!(matches!(recs[2].event_type, AuditEventType::SystemAccess));
    assert!(matches!(
        recs[3].event_type,
        AuditEventType::SecurityViolation
    ));
    assert_eq!(recs[3].metadata["error_message"], "refused");
    assert_eq!(recs[4].metadata["reason"], "shutdown");
}

#[tokio::test]
async fn tool_events_distinguish_success_and_failure() {
    let (logger, storage) = audit_pair();
    let audit = MCPAuditLogger::new(logger);
    audit
        .log_tool_enablement("srv", "t", true, u(), s())
        .await
        .unwrap();
    audit
        .log_tool_enablement("srv", "t", false, u(), s())
        .await
        .unwrap();
    audit
        .log_tool_execution("srv", "t", &exec(true), u(), s())
        .await
        .unwrap();
    audit
        .log_tool_execution("srv", "t", &exec(false), None, None)
        .await
        .unwrap();
    audit
        .log_tool_permission_check("srv", "t", true, "ok", u(), s())
        .await
        .unwrap();
    audit
        .log_tool_permission_check("srv", "t", false, "no", u(), s())
        .await
        .unwrap();

    let recs = all_records(&storage).await;
    assert_eq!(recs[0].action, "tool_enable");
    assert_eq!(recs[1].action, "tool_disable");
    assert!(matches!(recs[0].event_type, AuditEventType::Authorization));
    assert_eq!(recs[2].action, "tool_execute");
    assert!(matches!(recs[2].event_type, AuditEventType::DataAccess));
    assert_eq!(recs[2].metadata["has_result"], true);
    assert_eq!(recs[2].metadata["execution_time_ms"], 42);
    assert!(matches!(
        recs[3].event_type,
        AuditEventType::SecurityViolation
    ));
    assert_eq!(recs[3].metadata["error_message"], "kaboom");
    assert_eq!(recs[3].user_id, None);
    assert_eq!(recs[2].resource, "mcp_tool:srv.t");
    assert_eq!(recs[4].action, "tool_access_granted");
    assert_eq!(recs[5].action, "tool_access_denied");
    assert!(matches!(
        recs[5].event_type,
        AuditEventType::SecurityViolation
    ));
    assert_eq!(recs[5].metadata["reason"], "no");
}

#[tokio::test]
async fn pool_health_and_protocol_events() {
    let (logger, storage) = audit_pair();
    let audit = MCPAuditLogger::new(logger);
    audit
        .log_connection_pool_event("srv", "acquired", json!({"n": 3}), u(), s())
        .await
        .unwrap();
    audit
        .log_health_check("srv", true, json!({}), u(), s())
        .await
        .unwrap();
    audit
        .log_health_check("srv", false, json!({"e": 1}), u(), s())
        .await
        .unwrap();
    audit
        .log_protocol_validation("request", true, None, u(), s())
        .await
        .unwrap();
    audit
        .log_protocol_validation("request", false, Some("bad".into()), u(), s())
        .await
        .unwrap();

    let recs = all_records(&storage).await;
    assert_eq!(recs[0].action, "connection_pool_acquired");
    assert_eq!(recs[0].resource, "mcp_connection_pool:srv");
    assert_eq!(recs[1].action, "health_check_passed");
    assert_eq!(recs[2].action, "health_check_failed");
    assert!(matches!(
        recs[2].event_type,
        AuditEventType::SecurityViolation
    ));
    assert_eq!(recs[3].action, "protocol_validation_passed");
    assert_eq!(recs[4].action, "protocol_validation_failed");
    assert_eq!(recs[4].metadata["error_details"], "bad");
    assert_eq!(recs[4].resource, "mcp_protocol");
}

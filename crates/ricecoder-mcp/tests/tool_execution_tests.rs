#![allow(dead_code)]
mod common;

use std::{collections::HashMap, sync::Arc, time::Duration};

use common::{all_records, audit_pair, Reply, ScriptedTransport};
use ricecoder_mcp::analytics::MCPAnalyticsAggregator;
use ricecoder_mcp::{
    error::ToolError,
    permissions::{MCPPermissionManager, PermissionLevelConfig, PermissionRule},
    tool_execution::{
        ErrorCategory, ExecutionStatus, MCPToolExecutor, ProcessedData, ToolExecutionContext,
        ToolExecutionResult, ToolExecutor, ToolResultProcessor,
    },
    transport::MCPMessage,
    MCPAuditLogger, MCRBACManager,
};
use ricecoder_security::access_control::AccessControl;
use serde_json::json;

fn permissions(rules: &[(&str, PermissionLevelConfig)]) -> Arc<MCPPermissionManager> {
    let mut pm = MCPPermissionManager::new();
    for (pattern, level) in rules {
        pm.add_global_rule(PermissionRule {
            pattern: (*pattern).into(),
            level: level.clone(),
            agent_id: None,
        })
        .unwrap();
    }
    Arc::new(pm)
}

fn allow_all() -> Arc<MCPPermissionManager> {
    permissions(&[("*", PermissionLevelConfig::Allow)])
}

fn ctx(tool: &str) -> ToolExecutionContext {
    ToolExecutionContext {
        tool_name: tool.into(),
        parameters: HashMap::from([("q".to_string(), json!("v"))]),
        user_id: Some("alice".into()),
        session_id: Some("s1".into()),
        timeout: Duration::from_secs(5),
        metadata: HashMap::from([("m".to_string(), "1".to_string())]),
    }
}

fn executor(t: Arc<ScriptedTransport>, pm: Arc<MCPPermissionManager>) -> MCPToolExecutor {
    MCPToolExecutor::new("srv".into(), t, pm)
}

fn error_text(r: &ToolExecutionResult) -> (&str, &str) {
    let e = r.error.as_ref().expect("error expected");
    (e.error_type.as_str(), e.error.as_str())
}

#[tokio::test]
async fn allowed_tool_is_sent_over_the_transport_and_returns_the_result() {
    let t = ScriptedTransport::new(Reply::Ok(json!({"out": 1})));
    let ex = executor(t.clone(), allow_all());
    let r = ex.execute(&ctx("echo")).await.unwrap();
    assert!(r.success, "{:?}", r.error);
    assert_eq!(r.result, Some(json!({"out": 1})));
    assert_eq!(r.metadata["m"], "1");
    assert_eq!(t.sent_methods(), ["tools/echo"]);
    match &t.sent.lock().unwrap()[0] {
        MCPMessage::Request(req) => {
            assert_eq!(req.params, json!({"q": "v"}));
            assert!(req.id.starts_with("req_"));
        }
        other => panic!("unexpected {other:?}"),
    }
    let stats = ex.get_tool_stats("echo").await.unwrap();
    assert_eq!(
        (
            stats.total_calls,
            stats.successful_calls,
            stats.failed_calls
        ),
        (1, 1, 0)
    );
    assert_eq!(stats.success_rate(), 100.0);
    assert_eq!(stats.failure_rate(), 0.0);
    assert!(ex.get_tool_stats("other").await.is_none());
    assert_eq!(ex.get_all_stats().await.len(), 1);
}

#[tokio::test]
async fn denied_and_unmatched_tools_never_reach_the_transport() {
    let t = ScriptedTransport::new(Reply::Ok(json!(1)));
    let ex = executor(
        t.clone(),
        permissions(&[
            ("blocked*", PermissionLevelConfig::Deny),
            ("ask*", PermissionLevelConfig::Ask),
        ]),
    );
    for tool in ["blocked-tool", "unknown-tool", "ask-tool"] {
        let r = ex.execute(&ctx(tool)).await.unwrap();
        assert!(!r.success, "{tool}");
        assert_eq!(error_text(&r), ("permission_denied", "Permission denied"));
        assert_eq!(r.execution_time_ms, 0);
    }
    assert!(t.sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn permission_denials_are_audited() {
    let (logger, storage) = audit_pair();
    let t = ScriptedTransport::new(Reply::Ok(json!(1)));
    let ex = MCPToolExecutor::with_audit_logger(
        "srv".into(),
        t,
        permissions(&[]),
        Arc::new(MCPAuditLogger::new(logger)),
    );
    ex.execute(&ctx("x")).await.unwrap();
    let recs = all_records(&storage).await;
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].action, "tool_access_denied");
    assert_eq!(recs[0].resource, "mcp_tool:srv.x");
    assert_eq!(recs[0].user_id.as_deref(), Some("alice"));
}

#[tokio::test]
async fn rpc_error_wrong_id_unexpected_message_and_transport_failure_are_reported() {
    let cases = [
        (
            Reply::RpcError(-32601, "nope".into()),
            "execution_error",
            "MCP error -32601: nope",
        ),
        (Reply::WrongId, "execution_error", "Response ID mismatch"),
        (
            Reply::Notification,
            "execution_error",
            "Unexpected response type",
        ),
        (
            Reply::TransportFailure,
            "execution_error",
            "Transport error: ",
        ),
    ];
    for (reply, kind, text) in cases {
        let ex = executor(ScriptedTransport::new(reply), allow_all());
        let r = ex.execute(&ctx("t")).await.unwrap();
        assert!(!r.success);
        let (k, e) = error_text(&r);
        assert_eq!(k, kind);
        assert!(e.contains(text), "{e}");
        let stats = ex.get_tool_stats("t").await.unwrap();
        assert_eq!(stats.failed_calls, 1);
        assert_eq!(stats.failure_rate(), 100.0);
    }
}

#[tokio::test]
async fn silent_server_times_out() {
    let ex = executor(ScriptedTransport::new(Reply::Never), allow_all());
    let mut c = ctx("slow");
    c.timeout = Duration::from_millis(20);
    let r = ex.execute(&c).await.unwrap();
    assert_eq!(error_text(&r), ("timeout", "Timeout after 20ms"));
}

#[tokio::test]
async fn successful_results_are_cached_and_failures_are_not() {
    let t = ScriptedTransport::new(Reply::Ok(json!("a")));
    let ex = executor(t.clone(), allow_all()).with_caching();
    let first = ex.execute(&ctx("c")).await.unwrap();
    let second = ex.execute(&ctx("c")).await.unwrap();
    assert_eq!(first.result, second.result);
    assert_eq!(t.sent_methods().len(), 1);
    let mut other = ctx("c");
    other.parameters.insert("q".into(), json!("different"));
    ex.execute(&other).await.unwrap();
    assert_eq!(t.sent_methods().len(), 2);

    let t = ScriptedTransport::new(Reply::RpcError(1, "bad".into()));
    let ex = executor(t.clone(), allow_all()).with_caching();
    ex.execute(&ctx("c")).await.unwrap();
    ex.execute(&ctx("c")).await.unwrap();
    assert_eq!(t.sent_methods().len(), 2);
}

#[tokio::test]
async fn cache_key_depends_on_tool_params_and_user_but_not_session() {
    let ex = executor(ScriptedTransport::new(Reply::Never), allow_all());
    let base = ctx("a");
    let key = ex.generate_cache_key(&base);
    assert!(key.starts_with("tool_a_"));
    assert_eq!(key, ex.generate_cache_key(&base));
    let mut s = base.clone();
    s.session_id = Some("other".into());
    assert_eq!(key, ex.generate_cache_key(&s));
    let mut u = base.clone();
    u.user_id = Some("bob".into());
    assert_ne!(key, ex.generate_cache_key(&u));
    assert_ne!(key, ex.generate_cache_key(&ctx("b")));

    let ok = ToolExecutionResult {
        tool_name: "a".into(),
        success: true,
        result: None,
        error: None,
        execution_time_ms: 0,
        timestamp: std::time::SystemTime::now(),
        metadata: HashMap::new(),
    };
    assert!(ex.is_cache_result_valid(&ok, &base));
    let mut failed = ok.clone();
    failed.success = false;
    assert!(!ex.is_cache_result_valid(&failed, &base));
    let mut wrong_tool = ok;
    wrong_tool.tool_name = "z".into();
    assert!(!ex.is_cache_result_valid(&wrong_tool, &base));
}

#[tokio::test]
async fn rbac_without_roles_denies_even_when_permission_manager_allows() {
    let rbac = Arc::new(MCRBACManager::new(
        Arc::new(AccessControl::new()),
        allow_all(),
    ));
    let t = ScriptedTransport::new(Reply::Ok(json!(1)));
    let ex = executor(t.clone(), allow_all()).with_rbac_manager(rbac);
    let r = ex.execute(&ctx("tool")).await.unwrap();
    assert_eq!(error_text(&r), ("rbac_denied", "RBAC access denied"));
    assert!(t.sent.lock().unwrap().is_empty());
    // without a user id the RBAC gate is skipped
    let mut anon = ctx("tool");
    anon.user_id = None;
    assert!(ex.execute(&anon).await.unwrap().success);
}

#[tokio::test]
async fn executions_are_audited_and_recorded_in_analytics() {
    let (logger, storage) = audit_pair();
    let analytics = Arc::new(MCPAnalyticsAggregator::new());
    let t = ScriptedTransport::new(Reply::Ok(json!(1)));
    let ex = MCPToolExecutor::with_timeout_and_audit(
        "srv".into(),
        t,
        allow_all(),
        Arc::new(MCPAuditLogger::new(logger)),
        Duration::from_secs(1),
    )
    .with_analytics(analytics.clone());
    ex.execute(&ctx("tool")).await.unwrap();
    let recs = all_records(&storage).await;
    assert_eq!(recs[0].action, "tool_execute");
    assert_eq!(recs[0].metadata["success"], true);
    let data = analytics.usage_data.read().await;
    assert_eq!(data.len(), 1);
    assert_eq!(data[0].tool_name.as_deref(), Some("tool"));
    assert_eq!(data[0].server_id, "srv");
    assert!(data[0].success);
}

#[tokio::test]
async fn metadata_and_listing_are_not_backed_by_the_server_yet() {
    let ex = MCPToolExecutor::with_timeout(
        "srv".into(),
        ScriptedTransport::new(Reply::Never),
        allow_all(),
        Duration::from_secs(1),
    );
    assert!(ex.get_tool_metadata("x").await.unwrap().is_none());
    assert!(ex.list_tools().await.unwrap().is_empty());
    ex.validate_parameters("x", &HashMap::new()).await.unwrap();
}

fn result(
    success: bool,
    value: Option<serde_json::Value>,
    error_type: Option<&str>,
) -> ToolExecutionResult {
    ToolExecutionResult {
        tool_name: "t".into(),
        success,
        result: value,
        error: error_type.map(|k| ToolError::new("t".into(), "e".into(), k.into())),
        execution_time_ms: 9,
        timestamp: std::time::SystemTime::now(),
        metadata: HashMap::from([("k".to_string(), "v".to_string())]),
    }
}

#[test]
fn result_processor_summarises_successful_payloads() {
    let cases = [
        (Some(json!("s")), "Text"),
        (Some(json!(2.5)), "Number"),
        (Some(json!(true)), "Boolean"),
        (Some(json!([1, 2, 3])), "Array"),
        (Some(json!({"a": 1})), "Object"),
        (Some(json!(null)), "Empty"),
        (None, "Empty"),
    ];
    for (value, expected) in cases {
        let p = ToolResultProcessor::process_result(&result(true, value, None)).unwrap();
        assert!(matches!(p.status, ExecutionStatus::Success));
        assert_eq!(p.execution_time_ms, 9);
        assert_eq!(p.metadata["k"], "v");
        let got = match p.data {
            ProcessedData::Text(ref s) => {
                assert_eq!(s, "s");
                "Text"
            }
            ProcessedData::Number(n) => {
                assert_eq!(n, 2.5);
                "Number"
            }
            ProcessedData::Boolean(b) => {
                assert!(b);
                "Boolean"
            }
            ProcessedData::Array(n) => {
                assert_eq!(n, 3);
                "Array"
            }
            ProcessedData::Object(n) => {
                assert_eq!(n, 1);
                "Object"
            }
            ProcessedData::Empty => "Empty",
        };
        assert_eq!(got, expected);
    }
}

#[test]
fn result_processor_categorises_failures() {
    let cases = [
        (Some("permission_denied"), "PermissionDenied"),
        (Some("parameter_validation"), "InvalidParameters"),
        (Some("timeout"), "Timeout"),
        (Some("execution_error"), "ExecutionFailed"),
        (Some("not_found"), "ToolNotFound"),
        (Some("weird"), "Unknown"),
        (None, "Unknown"),
    ];
    for (kind, expected) in cases {
        let p = ToolResultProcessor::process_result(&result(false, None, kind)).unwrap();
        let ExecutionStatus::Failed(cat) = p.status else {
            panic!("expected failure")
        };
        let got = match cat {
            ErrorCategory::PermissionDenied => "PermissionDenied",
            ErrorCategory::InvalidParameters => "InvalidParameters",
            ErrorCategory::Timeout => "Timeout",
            ErrorCategory::ExecutionFailed => "ExecutionFailed",
            ErrorCategory::ToolNotFound => "ToolNotFound",
            ErrorCategory::Unknown => "Unknown",
        };
        assert_eq!(got, expected);
        assert!(matches!(p.data, ProcessedData::Empty));
    }
}

use std::{collections::HashMap, sync::Arc};

use chrono::{Duration, Utc};
use ricecoder_mcp::analytics::{
    MCPAnalyticsAggregator, MCPEnterpriseDashboard, MCPUsageData, OperationType,
};

fn data(
    server: &str,
    tool: Option<&str>,
    op: OperationType,
    ok: bool,
    ms: Option<u64>,
) -> MCPUsageData {
    MCPUsageData {
        timestamp: Utc::now(),
        server_id: server.into(),
        tool_name: tool.map(String::from),
        operation_type: op,
        user_id: None,
        session_id: None,
        success: ok,
        execution_time_ms: ms,
        error_message: None,
        metadata: HashMap::new(),
    }
}

#[tokio::test]
async fn health_check_records_failure_message_only_on_failure() {
    let a = MCPAnalyticsAggregator::default();
    a.record_health_check("s", true, 12, Some("u".into()), None)
        .await;
    a.record_health_check("s", false, 30, None, Some("sess".into()))
        .await;
    let d = a.usage_data.read().await;
    assert_eq!(d.len(), 2);
    assert!(matches!(d[0].operation_type, OperationType::HealthCheck));
    assert_eq!(d[0].error_message, None);
    assert_eq!(d[0].user_id.as_deref(), Some("u"));
    assert_eq!(d[1].error_message.as_deref(), Some("Health check failed"));
    assert_eq!(d[1].execution_time_ms, Some(30));
    assert_eq!(d[1].session_id.as_deref(), Some("sess"));
}

#[tokio::test]
async fn dashboard_aggregates_a_time_window() {
    let a = Arc::new(MCPAnalyticsAggregator::new());
    a.record_usage(data(
        "s1",
        Some("grep"),
        OperationType::ToolExecution,
        true,
        Some(10),
    ))
    .await;
    a.record_usage(data(
        "s1",
        Some("grep"),
        OperationType::ToolExecution,
        false,
        Some(30),
    ))
    .await;
    a.record_usage(data(
        "s2",
        Some("find"),
        OperationType::ToolExecution,
        true,
        None,
    ))
    .await;
    a.record_usage(data("s2", None, OperationType::HealthCheck, true, Some(20)))
        .await;
    let mut old = data(
        "s3",
        Some("old"),
        OperationType::ErrorRecovery,
        false,
        Some(1),
    );
    old.timestamp = Utc::now() - Duration::days(30);
    a.record_usage(old).await;

    let dash = MCPEnterpriseDashboard::new(a);
    let report = dash
        .generate_dashboard_report(
            Utc::now() - Duration::hours(1),
            Utc::now() + Duration::hours(1),
        )
        .await
        .unwrap();
    let u = &report.usage_report;
    assert_eq!(u.total_operations, 4);
    assert_eq!(u.successful_operations, 3);
    assert_eq!(u.failed_operations, 1);
    assert_eq!(u.average_execution_time_ms, Some(20.0));
    assert_eq!(u.operations_by_type[&OperationType::ToolExecution], 3);
    assert_eq!(u.operations_by_type[&OperationType::HealthCheck], 1);
    assert_eq!(u.top_tools[0], ("grep".to_string(), 2));
    assert_eq!(u.top_servers.len(), 2);
    assert!(u.top_servers.iter().all(|(_, n)| *n == 2));
    let k = &report.key_metrics;
    assert_eq!(k.total_tool_executions, 3);
    assert_eq!(k.active_servers, 2);
    assert_eq!(k.error_rate, 0.25);
    assert_eq!(k.average_response_time_ms, 20.0);
}

#[tokio::test]
async fn empty_window_yields_zeroed_report() {
    let dash = MCPEnterpriseDashboard::new(Arc::new(MCPAnalyticsAggregator::new()));
    let r = dash
        .generate_dashboard_report(Utc::now() - Duration::hours(1), Utc::now())
        .await
        .unwrap();
    assert_eq!(r.usage_report.total_operations, 0);
    assert_eq!(r.usage_report.average_execution_time_ms, None);
    assert_eq!(r.key_metrics.error_rate, 0.0);
    assert_eq!(r.key_metrics.average_response_time_ms, 0.0);
    assert!(r.alerts.is_empty());

    // operations without any timing information average to None, not zero
    let a = Arc::new(MCPAnalyticsAggregator::new());
    a.record_usage(data("s", None, OperationType::ServerDiscovery, true, None))
        .await;
    let r = MCPEnterpriseDashboard::new(a)
        .generate_dashboard_report(
            Utc::now() - Duration::hours(1),
            Utc::now() + Duration::hours(1),
        )
        .await
        .unwrap();
    assert_eq!(r.usage_report.average_execution_time_ms, None);
}

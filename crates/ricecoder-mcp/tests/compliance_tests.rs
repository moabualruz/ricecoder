#![allow(dead_code)]
mod common;

use std::sync::Arc;

use chrono::{Duration, Utc};
use common::{all_records, audit_pair};
use ricecoder_mcp::{
    compliance::{
        ComplianceReportType, ComplianceStatus, HealthStatus, MCPComplianceMonitor,
        MCPEnterpriseMonitor, MCPMonitoringMetrics, ViolationSeverity,
    },
    error::Error,
    MCPAuditLogger,
};
use serde_json::json;

fn monitor() -> (
    MCPComplianceMonitor,
    Arc<ricecoder_security::MemoryAuditStorage>,
) {
    let (logger, storage) = audit_pair();
    (
        MCPComplianceMonitor::new(Arc::new(MCPAuditLogger::new(logger))),
        storage,
    )
}

async fn violate(
    m: &MCPComplianceMonitor,
    t: ComplianceReportType,
    sev: ViolationSeverity,
    desc: &str,
) -> String {
    m.record_violation(
        t,
        sev,
        desc.into(),
        "res".into(),
        Some("u".into()),
        json!({"d": 1}),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn record_violation_stores_and_audits() {
    let (m, storage) = monitor();
    let id = violate(
        &m,
        ComplianceReportType::Gdpr,
        ViolationSeverity::Low,
        "leak",
    )
    .await;
    let all = m.get_violations(None, None, None).await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].id, id);
    assert!(!all[0].resolved);
    assert_eq!(all[0].resource, "res");
    assert_eq!(all[0].user_id.as_deref(), Some("u"));
    let recs = all_records(&storage).await;
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].action, "protocol_validation_failed");
    assert_eq!(recs[0].metadata["error_details"], "leak");
    assert_eq!(recs[0].metadata["message_type"], "compliance_violation");
}

#[tokio::test]
async fn resolve_violation_marks_resolved_and_reports_unknown_ids() {
    let (m, _s) = monitor();
    let id = violate(
        &m,
        ComplianceReportType::Hipaa,
        ViolationSeverity::High,
        "x",
    )
    .await;
    assert!(m.resolve_violation(&id).await.unwrap());
    assert!(!m.resolve_violation("missing").await.unwrap());
    let v = &m.get_violations(None, None, None).await.unwrap()[0];
    assert!(v.resolved);
    assert!(v.resolved_at.is_some());
}

#[tokio::test]
async fn get_violations_filters_by_type_since_and_limit() {
    let (m, _s) = monitor();
    violate(&m, ComplianceReportType::Gdpr, ViolationSeverity::Low, "a").await;
    violate(&m, ComplianceReportType::Hipaa, ViolationSeverity::Low, "b").await;
    violate(&m, ComplianceReportType::Gdpr, ViolationSeverity::Low, "c").await;
    let gdpr = m
        .get_violations(Some(ComplianceReportType::Gdpr), None, None)
        .await
        .unwrap();
    assert_eq!(gdpr.len(), 2);
    assert!(gdpr.windows(2).all(|w| w[0].timestamp >= w[1].timestamp));
    assert_eq!(
        m.get_violations(None, None, Some(1)).await.unwrap().len(),
        1
    );
    let future = Utc::now() + Duration::hours(1);
    assert!(m
        .get_violations(None, Some(future), None)
        .await
        .unwrap()
        .is_empty());
    let past = Utc::now() - Duration::hours(1);
    assert_eq!(
        m.get_violations(None, Some(past), None)
            .await
            .unwrap()
            .len(),
        3
    );
    // Custom types compare by variant only
    assert!(m
        .get_violations(Some(ComplianceReportType::Custom("z".into())), None, None)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn max_violations_evicts_oldest() {
    let (m, _s) = monitor();
    let m = m.with_config(2, 365);
    let first = violate(&m, ComplianceReportType::Gdpr, ViolationSeverity::Low, "1").await;
    violate(&m, ComplianceReportType::Gdpr, ViolationSeverity::Low, "2").await;
    violate(&m, ComplianceReportType::Gdpr, ViolationSeverity::Low, "3").await;
    let all = m.get_violations(None, None, None).await.unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|v| v.id != first));
}

#[tokio::test]
async fn cleanup_removes_only_expired_violations() {
    let (m, _s) = monitor();
    let m = m.with_config(100, 0);
    violate(
        &m,
        ComplianceReportType::Gdpr,
        ViolationSeverity::Low,
        "old",
    )
    .await;
    assert_eq!(m.cleanup_old_violations().await.unwrap(), 1);
    assert!(m.get_violations(None, None, None).await.unwrap().is_empty());

    let (m, _s) = monitor();
    violate(
        &m,
        ComplianceReportType::Gdpr,
        ViolationSeverity::Low,
        "fresh",
    )
    .await;
    assert_eq!(m.cleanup_old_violations().await.unwrap(), 0);
}

#[tokio::test]
async fn report_status_reflects_severity() {
    let (m, _s) = monitor();
    let start = Utc::now() - Duration::hours(1);
    let end = Utc::now() + Duration::hours(1);
    let r = m
        .generate_report(ComplianceReportType::Soc2Type2, start, end)
        .await
        .unwrap();
    assert_eq!(r.total_violations, 0);
    assert!(matches!(r.compliance_status, ComplianceStatus::Compliant));

    for _ in 0..6 {
        violate(
            &m,
            ComplianceReportType::Soc2Type2,
            ViolationSeverity::High,
            "h",
        )
        .await;
    }
    let r = m
        .generate_report(ComplianceReportType::Soc2Type2, start, end)
        .await
        .unwrap();
    assert_eq!(r.total_violations, 6);
    assert_eq!(r.unresolved_violations, 6);
    assert_eq!(r.severity_breakdown[&ViolationSeverity::High], 6);
    assert!(matches!(r.compliance_status, ComplianceStatus::AtRisk));

    let crit = violate(
        &m,
        ComplianceReportType::Soc2Type2,
        ViolationSeverity::Critical,
        "c",
    )
    .await;
    let r = m
        .generate_report(ComplianceReportType::Soc2Type2, start, end)
        .await
        .unwrap();
    assert!(matches!(
        r.compliance_status,
        ComplianceStatus::NonCompliant
    ));
    m.resolve_violation(&crit).await.unwrap();
    let r = m
        .generate_report(ComplianceReportType::Soc2Type2, start, end)
        .await
        .unwrap();
    assert_eq!(r.unresolved_violations, 6);
    assert!(matches!(r.compliance_status, ComplianceStatus::AtRisk));
    // other report types are not mixed in
    let other = m
        .generate_report(ComplianceReportType::Gdpr, start, end)
        .await
        .unwrap();
    assert_eq!(other.total_violations, 0);
}

fn metrics(
    ts: chrono::DateTime<Utc>,
    total: u64,
    failed: u64,
    auth_total: u64,
    auth_failed: u64,
    violations: usize,
) -> MCPMonitoringMetrics {
    MCPMonitoringMetrics {
        timestamp: ts,
        server_count: 2,
        active_connections: 4,
        tool_executions_total: total,
        tool_executions_success: total - failed,
        tool_executions_failed: failed,
        average_response_time_ms: 10.0,
        auth_attempts_total: auth_total,
        auth_attempts_success: auth_total - auth_failed,
        auth_attempts_failed: auth_failed,
        violations_recorded: violations,
        active_sessions: 1,
    }
}

#[tokio::test]
async fn enterprise_monitor_history_and_current() {
    let mon = MCPEnterpriseMonitor::new();
    assert!(mon.get_current_metrics().await.is_none());
    let now = Utc::now();
    mon.record_metrics(metrics(now, 0, 0, 0, 0, 0)).await;
    mon.record_metrics(metrics(now, 10, 1, 0, 0, 0)).await;
    assert_eq!(
        mon.get_current_metrics()
            .await
            .unwrap()
            .tool_executions_total,
        10
    );
    let hist = mon.get_metrics_history(None).await;
    assert_eq!(hist.len(), 2);
    assert_eq!(hist[0].tool_executions_total, 10);
    assert_eq!(mon.get_metrics_history(Some(1)).await.len(), 1);
}

#[tokio::test]
async fn monitoring_report_aggregates_and_assesses_health() {
    let start = Utc::now() - Duration::hours(1);
    let end = Utc::now() + Duration::hours(1);
    let mon = MCPEnterpriseMonitor::new();
    assert!(matches!(
        mon.generate_monitoring_report(start, end).await,
        Err(Error::ValidationError(_))
    ));

    let cases = [
        (metrics(Utc::now(), 10, 0, 10, 0, 0), "Healthy"),
        (metrics(Utc::now(), 10, 3, 10, 0, 0), "Warning"),
        (metrics(Utc::now(), 10, 0, 10, 2, 0), "Warning"),
        (metrics(Utc::now(), 10, 0, 10, 0, 6), "Warning"),
        (metrics(Utc::now(), 10, 6, 10, 0, 0), "Critical"),
        (metrics(Utc::now(), 10, 0, 10, 4, 0), "Critical"),
        (metrics(Utc::now(), 10, 0, 10, 0, 11), "Critical"),
    ];
    for (m, expected) in cases {
        let mon = MCPEnterpriseMonitor::new();
        mon.record_metrics(m).await;
        let r = mon.generate_monitoring_report(start, end).await.unwrap();
        let got = match r.health_status {
            HealthStatus::Healthy => "Healthy",
            HealthStatus::Warning => "Warning",
            HealthStatus::Critical => "Critical",
            HealthStatus::Unknown => "Unknown",
        };
        assert_eq!(got, expected);
        assert_eq!(r.metrics_samples, 1);
        assert_eq!(r.average_servers, 2.0);
        assert_eq!(r.average_connections, 4.0);
        assert_eq!(r.total_tool_executions, 10);
        assert_eq!(r.total_auth_attempts, 10);
    }

    mon.record_metrics(metrics(Utc::now() - Duration::days(5), 1, 0, 1, 0, 0))
        .await;
    assert!(mon.generate_monitoring_report(start, end).await.is_err());
}

#[tokio::test]
async fn report_excludes_violations_after_the_period_end() {
    let (m, _s) = monitor();
    violate(
        &m,
        ComplianceReportType::Gdpr,
        ViolationSeverity::Critical,
        "now",
    )
    .await;
    let r = m
        .generate_report(
            ComplianceReportType::Gdpr,
            Utc::now() - Duration::days(2),
            Utc::now() - Duration::days(1),
        )
        .await
        .unwrap();
    assert_eq!(r.total_violations, 0);
    assert!(r.violations.is_empty());
    assert!(matches!(r.compliance_status, ComplianceStatus::Compliant));
}

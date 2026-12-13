//! GDPR/HIPAA compliance flows, with exports and sessions confined to tempdirs.

use std::{fs, sync::Arc};

use chrono::Utc;
use ricecoder_security::audit::{AuditLogger, AuditQuery, AuditStorage, MemoryAuditStorage};
use ricecoder_sessions::{
    ComplianceManager, DataErasureRequest, DataExportFormat, DataExportRequest,
    DataMinimizationSettings, DataRetentionPolicy, DataType, ErasureReason, PrivacySettings,
    Session, SessionContext, SessionError, SessionMode, SessionStore,
};
use tempfile::TempDir;

struct Env {
    tmp: TempDir,
    store: SessionStore,
    audit: Arc<MemoryAuditStorage>,
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    Env {
        tmp,
        store,
        audit: Arc::new(MemoryAuditStorage::new()),
    }
}

fn manager(env: &Env) -> ComplianceManager {
    ComplianceManager::new(env.store.clone())
        .with_export_dir(env.tmp.path().join("exports"))
        .with_audit_logger(AuditLogger::new(env.audit.clone()))
}

fn export_request(user: &str, format: DataExportFormat) -> DataExportRequest {
    DataExportRequest {
        user_id: user.into(),
        format,
        include_audit_logs: true,
        include_session_data: true,
        include_sharing_history: true,
        requested_at: Utc::now(),
        completed_at: None,
    }
}

fn erasure(types: Vec<DataType>, all: bool) -> DataErasureRequest {
    DataErasureRequest {
        user_id: "u1".into(),
        reason: ErasureReason::UserRequest,
        erase_all_data: all,
        data_types_to_erase: types,
        requested_at: Utc::now(),
        completed_at: None,
    }
}

async fn audit_records(env: &Env) -> Vec<ricecoder_security::audit::AuditRecord> {
    env.audit
        .query_records(AuditQuery::default(), 100)
        .await
        .unwrap()
}

#[tokio::test]
async fn json_export_contains_requested_sections_and_is_audited() {
    let env = env();
    let path = manager(&env)
        .process_data_export(export_request("alice", DataExportFormat::Json))
        .await
        .unwrap();
    assert!(path.starts_with(env.tmp.path().join("exports")));
    assert_eq!(path.extension().unwrap(), "json");
    let name = path.file_name().unwrap().to_string_lossy().to_string();
    assert!(name.starts_with("data_export_alice_"));

    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["user_id"], "alice");
    assert_eq!(v["format"], "Json");
    assert!(v["sessions"].as_array().unwrap().is_empty());
    assert!(v["audit_logs"].as_array().unwrap().is_empty());
    assert!(v["sharing_history"].as_array().unwrap().is_empty());

    let records = audit_records(&env).await;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].action, "compliance_SessionShared");
    assert_eq!(records[0].user_id.as_deref(), Some("alice"));
}

#[tokio::test]
async fn export_omits_sections_that_were_not_requested() {
    let env = env();
    let mut req = export_request("bob", DataExportFormat::Json);
    req.include_audit_logs = false;
    req.include_session_data = false;
    req.include_sharing_history = false;
    let path = manager(&env).process_data_export(req).await.unwrap();
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert!(v.get("sessions").is_none());
    assert!(v.get("audit_logs").is_none());
    assert!(v.get("sharing_history").is_none());
}

#[tokio::test]
async fn export_formats_use_matching_extensions_and_envelopes() {
    let env = env();
    let m = manager(&env);

    let xml = m
        .process_data_export(export_request("c", DataExportFormat::Xml))
        .await
        .unwrap();
    assert_eq!(xml.extension().unwrap(), "xml");
    let body = fs::read_to_string(&xml).unwrap();
    assert!(body.starts_with("<data>") && body.ends_with("</data>"));
    assert!(body.contains("\"user_id\":\"c\""));

    let csv = m
        .process_data_export(export_request("c", DataExportFormat::Csv))
        .await
        .unwrap();
    assert_eq!(csv.extension().unwrap(), "csv");
    assert!(fs::read_to_string(&csv)
        .unwrap()
        .starts_with("field1,field2"));

    let pdf = m
        .process_data_export(export_request("c", DataExportFormat::Pdf))
        .await
        .unwrap();
    assert_eq!(pdf.extension().unwrap(), "pdf");
    let pdf_body = fs::read_to_string(&pdf).unwrap();
    assert!(pdf_body.starts_with("PDF:"));
    assert_ne!(xml, pdf);
}

#[tokio::test]
async fn export_without_audit_logger_still_succeeds() {
    let env = env();
    let m = ComplianceManager::new(env.store.clone())
        .with_export_dir(env.tmp.path().join("out"))
        .with_privacy_settings(PrivacySettings {
            enable_differential_privacy: false,
            enable_data_anonymization: false,
            enable_consent_management: false,
            enable_privacy_auditing: false,
        });
    let path = m
        .process_data_export(export_request("d", DataExportFormat::Json))
        .await
        .unwrap();
    assert!(path.is_file());
    assert!(audit_records(&env).await.is_empty());
}

#[tokio::test]
async fn erasure_requires_data_types_or_erase_all() {
    let env = env();
    let m = manager(&env);
    let err = m
        .process_data_erasure(erasure(vec![], false))
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::Invalid(msg) if msg.contains("data types")));
    assert!(
        audit_records(&env).await.is_empty(),
        "rejected requests are not logged"
    );
}

#[tokio::test]
async fn erasure_requests_are_logged_with_reason_and_types() {
    let env = env();
    let m = manager(&env);
    let n = m
        .process_data_erasure(erasure(
            vec![DataType::Sessions, DataType::AuditLogs],
            false,
        ))
        .await
        .unwrap();
    assert_eq!(n, 0);
    let n = m.process_data_erasure(erasure(vec![], true)).await.unwrap();
    assert_eq!(n, 0);
    let n = m
        .process_data_erasure(erasure(
            vec![
                DataType::SharingHistory,
                DataType::UserPreferences,
                DataType::All,
            ],
            false,
        ))
        .await
        .unwrap();
    assert_eq!(n, 0);

    let records = audit_records(&env).await;
    assert_eq!(records.len(), 3);
    assert!(records
        .iter()
        .all(|r| r.action == "compliance_RetentionViolation"));
    let first = records
        .iter()
        .find(|r| {
            r.metadata["compliance_event"]["metadata"]["data_types_erased"]
                .as_array()
                .map(|a| a.len())
                == Some(2)
        })
        .expect("event listing both data types");
    assert_eq!(
        first.metadata["compliance_event"]["metadata"]["erasure_reason"],
        "UserRequest"
    );
}

fn short_policy(days: u32, auto_delete: bool) -> DataRetentionPolicy {
    DataRetentionPolicy {
        session_data_retention_days: days,
        audit_log_retention_days: days,
        backup_retention_days: days,
        auto_delete_expired_data: auto_delete,
        data_minimization: DataMinimizationSettings {
            anonymize_ip_addresses: true,
            limit_unnecessary_collection: true,
            enable_data_purging: true,
            enable_data_export: true,
        },
    }
}

fn backdate_days(path: &std::path::Path, days: u64) {
    let f = fs::File::options().write(true).open(path).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86400))
        .unwrap();
}

#[tokio::test]
async fn retention_removes_expired_sessions_and_logs_a_warning() {
    let env = env();
    let old = Session::new(
        "old".into(),
        SessionContext::new("p".into(), "m".into(), SessionMode::Chat),
    );
    let fresh = Session::new(
        "fresh".into(),
        SessionContext::new("p".into(), "m".into(), SessionMode::Chat),
    );
    env.store.save(&old).await.unwrap();
    env.store.save(&fresh).await.unwrap();
    backdate_days(
        &env.store.sessions_dir().join(format!("{}.json", old.id)),
        40,
    );

    let m = manager(&env).with_retention_policy(short_policy(30, true));
    assert_eq!(m.apply_retention_policies().await.unwrap(), 1);
    assert!(!env.store.exists(&old.id));
    assert!(env.store.exists(&fresh.id));

    let records = audit_records(&env).await;
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].metadata["compliance_event"]["alert_level"],
        "Warning"
    );
    assert_eq!(
        records[0].metadata["compliance_event"]["metadata"]["items_cleaned"],
        1
    );
}

#[tokio::test]
async fn retention_is_a_no_op_when_auto_delete_is_off() {
    let env = env();
    let s = Session::new(
        "old".into(),
        SessionContext::new("p".into(), "m".into(), SessionMode::Chat),
    );
    env.store.save(&s).await.unwrap();
    backdate_days(
        &env.store.sessions_dir().join(format!("{}.json", s.id)),
        400,
    );

    let m = manager(&env).with_retention_policy(short_policy(30, false));
    assert_eq!(m.apply_retention_policies().await.unwrap(), 0);
    assert!(env.store.exists(&s.id));
    let records = audit_records(&env).await;
    assert_eq!(
        records[0].metadata["compliance_event"]["alert_level"],
        "Info"
    );
}

#[test]
fn consent_is_granted_by_default() {
    let env = env();
    assert!(manager(&env).validate_consent("u", "analytics").unwrap());
}

#[tokio::test]
async fn privacy_report_embeds_policy_and_settings() {
    let env = env();
    let report = manager(&env)
        .generate_privacy_report("carol")
        .await
        .unwrap();
    assert_eq!(report["user_id"], "carol");
    assert_eq!(report["compliance_status"], "compliant");
    assert_eq!(report["sessions_count"], 0);
    assert_eq!(
        report["data_retention_policy"]["session_data_retention_days"],
        2555
    );
    assert_eq!(
        report["privacy_settings"]["enable_consent_management"],
        true
    );
    assert!(report["last_activity"].is_string());
}

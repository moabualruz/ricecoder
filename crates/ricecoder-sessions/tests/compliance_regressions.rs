//! Regression tests for defects found while testing `ComplianceManager`.

use chrono::Utc;
use ricecoder_sessions::{
    ComplianceManager, DataExportFormat, DataExportRequest, SessionError, SessionStore,
};

#[tokio::test]
async fn export_rejects_user_ids_that_would_escape_the_export_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    let exports = tmp.path().join("exports");
    let manager = ComplianceManager::new(store).with_export_dir(exports.clone());

    for user in ["../escape", "a/b", "a\\b", ""] {
        let err = manager
            .process_data_export(DataExportRequest {
                user_id: user.into(),
                format: DataExportFormat::Json,
                include_audit_logs: false,
                include_session_data: false,
                include_sharing_history: false,
                requested_at: Utc::now(),
                completed_at: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, SessionError::Invalid(_)), "{user:?}: {err}");
    }
    assert!(!tmp.path().join("escape_x").exists());
    let leaked: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("data_export_"))
        .collect();
    assert!(leaked.is_empty(), "{leaked:?}");
}

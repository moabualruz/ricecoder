//! Sharing rules, permissions, expiry and analytics of `ShareService`.

use std::{collections::HashMap, sync::Arc};

use chrono::{Duration, Utc};
use ricecoder_security::{
    access_control::{AccessControl, Permission, Principal},
    audit::{AuditLogger, AuditQuery, AuditStorage, MemoryAuditStorage},
    encryption::KeyManager,
};
use ricecoder_sessions::{
    share::ShareActivityType, DataClassification, EnterpriseSharingPolicy, Message, MessageRole,
    Session, SessionContext, SessionError, SessionMode, SharePermissions, ShareService,
};

const BASE: &str = "https://share.example.test";

fn perms(history: bool, context: bool) -> SharePermissions {
    SharePermissions {
        read_only: true,
        include_history: history,
        include_context: context,
    }
}

fn principal(id: &str, roles: &[&str]) -> Principal {
    Principal {
        id: id.into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
        attributes: HashMap::new(),
    }
}

fn admin() -> Principal {
    principal("admin-1", &["admin"])
}

fn sharer_access() -> Arc<AccessControl> {
    let mut ac = AccessControl::new();
    ac.add_custom_role("sharer".into(), vec![Permission::SessionShare]);
    Arc::new(ac)
}

fn policy(class: DataClassification, days: Option<i64>) -> EnterpriseSharingPolicy {
    EnterpriseSharingPolicy {
        max_expiration_days: days,
        requires_approval: false,
        allowed_domains: vec![],
        compliance_logging: true,
        data_classification: class,
    }
}

fn session_with_data() -> Session {
    let mut ctx = SessionContext::new("p".into(), "m".into(), SessionMode::Chat);
    ctx.files.push("a.rs".into());
    ctx.custom.insert("k".into(), serde_json::json!(1));
    let mut s = Session::new("shared".into(), ctx);
    s.history.push(Message::new(MessageRole::User, "hi".into()));
    s
}

async fn actions(storage: &MemoryAuditStorage) -> Vec<String> {
    let mut a: Vec<String> = storage
        .query_records(AuditQuery::default(), 100)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.action)
        .collect();
    a.sort();
    a
}

#[tokio::test]
async fn share_url_is_built_from_the_base_url_and_validates_back_to_the_id() {
    let svc = ShareService::with_base_url(BASE.into());
    let share = svc
        .generate_share_link("s1", perms(true, true), None, &admin())
        .await
        .unwrap();
    let url = share.share_url.clone().unwrap();
    assert_eq!(url, format!("{BASE}/share/{}", share.id));
    assert_eq!(svc.validate_share_url(&url).unwrap(), share.id);
    assert!(share.expires_at.is_none());
    assert!(share.encrypted_session_data.is_none());
}

#[tokio::test]
async fn invalid_base_url_fails_generation() {
    let svc = ShareService::with_base_url("not a url".into());
    let err = svc
        .generate_share_link("s1", perms(true, true), None, &admin())
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::Invalid(m) if m.contains("base URL")));
}

#[test]
fn share_url_validation_rejects_foreign_malformed_and_non_uuid_urls() {
    let svc = ShareService::with_base_url(BASE.into());
    let id = uuid::Uuid::new_v4();
    for (url, needle) in [
        ("::::", "Invalid share URL"),
        (
            &format!("https://evil.test/share/{id}"),
            "unauthorized domain",
        ),
        (&format!("{BASE}/other/{id}"), "format"),
        (&format!("{BASE}/share/{id}/extra"), "format"),
        (&format!("{BASE}/share/not-a-uuid"), "share ID"),
        ("mailto:someone@share.example.test", "unauthorized domain"),
    ] {
        let err = svc.validate_share_url(url).unwrap_err();
        assert!(
            matches!(&err, SessionError::Invalid(m) if m.contains(needle)),
            "{url}: {err}"
        );
    }
}

#[tokio::test]
async fn get_share_distinguishes_missing_and_expired() {
    let svc = ShareService::with_base_url(BASE.into());
    assert!(matches!(
        svc.get_share("nope").await,
        Err(SessionError::ShareNotFound(id)) if id == "nope"
    ));
    let expired = svc
        .generate_share_link(
            "s",
            perms(true, true),
            Some(Duration::seconds(-5)),
            &admin(),
        )
        .await
        .unwrap();
    assert!(matches!(
        svc.get_share(&expired.id).await,
        Err(SessionError::ShareExpired(_))
    ));
    let live = svc
        .generate_share_link("s", perms(true, true), Some(Duration::hours(1)), &admin())
        .await
        .unwrap();
    assert_eq!(svc.get_share(&live.id).await.unwrap().id, live.id);
}

#[tokio::test]
async fn listing_hides_expired_shares_and_cleanup_removes_them() {
    let svc = ShareService::with_base_url(BASE.into());
    let a = svc
        .generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    let _gone = svc
        .generate_share_link(
            "A",
            perms(true, true),
            Some(Duration::seconds(-1)),
            &admin(),
        )
        .await
        .unwrap();
    let b = svc
        .generate_share_link("B", perms(true, true), Some(Duration::hours(2)), &admin())
        .await
        .unwrap();

    let mut ids: Vec<String> = svc
        .list_shares()
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    ids.sort();
    let mut expected = vec![a.id.clone(), b.id.clone()];
    expected.sort();
    assert_eq!(ids, expected);

    let for_a = svc.list_shares_for_session("A").unwrap();
    assert_eq!(for_a.len(), 1);
    assert_eq!(for_a[0].id, a.id);
    assert!(svc.list_shares_for_session("zzz").unwrap().is_empty());

    assert_eq!(svc.cleanup_expired_shares().unwrap(), 1);
    assert_eq!(svc.cleanup_expired_shares().unwrap(), 0);
}

#[tokio::test]
async fn invalidating_a_session_removes_all_its_shares() {
    let svc = ShareService::with_base_url(BASE.into());
    for _ in 0..2 {
        svc.generate_share_link("A", perms(true, true), None, &admin())
            .await
            .unwrap();
    }
    let keep = svc
        .generate_share_link("B", perms(true, true), None, &admin())
        .await
        .unwrap();
    assert_eq!(svc.invalidate_session_shares("A").unwrap(), 2);
    assert_eq!(svc.invalidate_session_shares("A").unwrap(), 0);
    let left = svc.list_shares().unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, keep.id);
}

#[tokio::test]
async fn clones_share_state_with_the_original() {
    let svc = ShareService::with_base_url(BASE.into());
    let twin = svc.clone();
    let share = svc
        .generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    assert_eq!(twin.get_share(&share.id).await.unwrap().session_id, "A");
    assert_eq!(twin.get_analytics().total_shares_created, 1);
}

#[tokio::test]
async fn shared_view_strips_history_and_context_per_permissions() {
    let svc = ShareService::new();
    let s = session_with_data();

    let full = svc.create_shared_session_view(&s, &perms(true, true));
    assert_eq!(full.history.len(), 1);
    assert_eq!(full.context.files, vec!["a.rs"]);

    let bare = svc.create_shared_session_view(&s, &perms(false, false));
    assert!(bare.history.is_empty());
    assert!(bare.context.files.is_empty());
    assert!(bare.context.custom.is_empty());
    assert_eq!(bare.id, s.id, "view keeps the original id");
    assert_eq!(s.history.len(), 1, "original is untouched");

    assert_eq!(svc.get_analytics().total_share_accesses, 2);
}

#[tokio::test]
async fn importing_creates_a_fresh_session_and_requires_a_live_share() {
    let svc = ShareService::with_base_url(BASE.into());
    let s = session_with_data();
    let share = svc
        .generate_share_link(&s.id, perms(true, true), None, &admin())
        .await
        .unwrap();
    let imported = svc
        .import_shared_session(&share.id, &s, Some("importer".into()))
        .await
        .unwrap();
    assert_ne!(imported.id, s.id);
    assert_eq!(imported.history.len(), 1);
    assert!(imported.created_at >= s.created_at);
    assert_eq!(imported.created_at, imported.updated_at);

    assert!(matches!(
        svc.import_shared_session("missing", &s, None).await,
        Err(SessionError::ShareNotFound(_))
    ));
}

#[tokio::test]
async fn revoking_removes_the_share_once() {
    let svc = ShareService::with_base_url(BASE.into());
    let share = svc
        .generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    svc.revoke_share(&share.id, None).await.unwrap();
    assert!(matches!(
        svc.get_share(&share.id).await,
        Err(SessionError::ShareNotFound(_))
    ));
    assert!(matches!(
        svc.revoke_share(&share.id, None).await,
        Err(SessionError::ShareNotFound(_))
    ));
}

#[tokio::test]
async fn url_lookup_counts_url_accesses() {
    let svc = ShareService::with_base_url(BASE.into());
    let share = svc
        .generate_share_link("A", perms(true, false), None, &admin())
        .await
        .unwrap();
    let url = share.share_url.clone().unwrap();
    let got = svc.get_share_by_url(&url).await.unwrap();
    assert_eq!(got.id, share.id);
    svc.get_share_by_url(&url).await.unwrap();
    let data = svc.get_analytics();
    assert_eq!(data.total_url_accesses, 2);
    assert_eq!(data.total_share_accesses, 2);
    assert_eq!(data.top_accessed_sessions, vec![("A".to_string(), 2)]);
    assert!(svc
        .get_share_by_url("https://evil.test/share/x")
        .await
        .is_err());
}

#[tokio::test]
async fn analytics_track_creation_permissions_activity_and_reset() {
    let svc = ShareService::with_base_url(BASE.into());
    svc.generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    svc.generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    svc.generate_share_link("B", perms(false, true), None, &admin())
        .await
        .unwrap();
    let data = svc.get_analytics();
    assert_eq!(data.total_shares_created, 3);
    assert_eq!(
        data.shares_by_permissions.get("ro=true,hist=true,ctx=true"),
        Some(&2)
    );
    assert_eq!(
        data.shares_by_permissions
            .get("ro=true,hist=false,ctx=true"),
        Some(&1)
    );
    assert_eq!(data.recent_activity.len(), 3);
    assert!(matches!(
        data.recent_activity[0].activity_type,
        ShareActivityType::Created
    ));
    assert!(data.enterprise_metrics.is_some());

    svc.reset_analytics();
    let data = svc.get_analytics();
    assert_eq!(data.total_shares_created, 0);
    assert!(data.shares_by_permissions.is_empty());
    assert!(data.recent_activity.is_empty());
}

#[tokio::test]
async fn recent_activity_keeps_only_the_last_hundred_entries() {
    let svc = ShareService::with_base_url(BASE.into());
    for i in 0..105 {
        svc.generate_share_link(&format!("s{i}"), perms(true, true), None, &admin())
            .await
            .unwrap();
    }
    let data = svc.get_analytics();
    assert_eq!(data.total_shares_created, 105);
    assert_eq!(data.recent_activity.len(), 100);
    assert_eq!(data.recent_activity[0].session_id, "s5");
    assert_eq!(data.recent_activity[99].session_id, "s104");
}

#[tokio::test]
async fn top_sessions_are_capped_at_ten_and_sorted_by_access_count() {
    let svc = ShareService::new();
    for i in 0..12 {
        let mut s = session_with_data();
        s.id = format!("sess-{i:02}");
        for _ in 0..=i {
            svc.create_shared_session_view(&s, &perms(true, true));
        }
    }
    let top = svc.get_analytics().top_accessed_sessions;
    assert_eq!(top.len(), 10);
    assert_eq!(top[0], ("sess-11".to_string(), 12));
    assert!(top.windows(2).all(|w| w[0].1 >= w[1].1));
}

#[tokio::test]
async fn permission_checks_follow_roles_and_classification() {
    let svc = ShareService::with_access_control(BASE.into(), sharer_access());
    let sharer = principal("s", &["sharer"]);
    let anon = principal("x", &[]);

    assert!(matches!(
        svc.generate_share_link("A", perms(true, true), None, &anon)
            .await,
        Err(SessionError::PermissionDenied(_))
    ));
    svc.generate_share_link("A", perms(true, true), None, &sharer)
        .await
        .unwrap();

    let confidential = svc
        .generate_share_link_with_policy(
            "A",
            perms(true, true),
            None,
            Some(policy(DataClassification::Confidential, None)),
            &sharer,
        )
        .await
        .unwrap();
    assert_eq!(
        confidential.policy.unwrap().data_classification,
        DataClassification::Confidential
    );

    let err = svc
        .generate_share_link_with_policy(
            "A",
            perms(true, true),
            None,
            Some(policy(DataClassification::Restricted, None)),
            &sharer,
        )
        .await
        .unwrap_err();
    assert!(matches!(err, SessionError::PermissionDenied(m) if m.contains("restricted")));

    let svc = ShareService::new();
    let restricted = svc
        .generate_share_link_with_policy(
            "A",
            perms(true, true),
            None,
            Some(policy(DataClassification::Restricted, None)),
            &admin(),
        )
        .await
        .unwrap();
    assert_eq!(
        restricted.policy.unwrap().data_classification,
        DataClassification::Restricted
    );
}

#[tokio::test]
async fn policy_caps_expiration_and_defaults_to_the_maximum() {
    let svc = ShareService::with_base_url(BASE.into());
    let p = policy(DataClassification::Internal, Some(1));

    let capped = svc
        .generate_share_link_with_policy(
            "A",
            perms(true, true),
            Some(Duration::days(10)),
            Some(p.clone()),
            &admin(),
        )
        .await
        .unwrap();
    let left = capped.expires_at.unwrap() - Utc::now();
    assert!(left <= Duration::days(1) && left > Duration::hours(23));

    let shorter = svc
        .generate_share_link_with_policy(
            "A",
            perms(true, true),
            Some(Duration::hours(2)),
            Some(p.clone()),
            &admin(),
        )
        .await
        .unwrap();
    let left = shorter.expires_at.unwrap() - Utc::now();
    assert!(left <= Duration::hours(2) && left > Duration::hours(1));

    let defaulted = svc
        .generate_share_link_with_policy("A", perms(true, true), None, Some(p), &admin())
        .await
        .unwrap();
    assert!(defaulted.expires_at.is_some());

    let unbounded = svc
        .generate_share_link_with_policy(
            "A",
            perms(true, true),
            Some(Duration::days(400)),
            Some(policy(DataClassification::Internal, None)),
            &admin(),
        )
        .await
        .unwrap();
    assert!(unbounded.expires_at.unwrap() - Utc::now() > Duration::days(399));
}

#[tokio::test]
async fn classification_metrics_count_shares_by_policy() {
    let svc = ShareService::with_base_url(BASE.into());
    for _ in 0..2 {
        svc.generate_share_link_with_policy(
            "A",
            perms(true, true),
            None,
            Some(policy(DataClassification::Internal, None)),
            &admin(),
        )
        .await
        .unwrap();
    }
    let metrics = svc.get_analytics().enterprise_metrics.unwrap();
    assert_eq!(metrics.shares_by_classification.get("Internal"), Some(&2));
    assert_eq!(metrics.compliance_events, 0);
    assert_eq!(metrics.policy_violations, 0);
}

#[test]
fn validate_enterprise_policy_caps_expiration_at_a_year() {
    let svc = ShareService::new();
    assert!(svc
        .validate_enterprise_policy(&policy(DataClassification::Public, Some(365)))
        .is_ok());
    assert!(svc
        .validate_enterprise_policy(&policy(DataClassification::Restricted, None))
        .is_ok());
    assert!(matches!(
        svc.validate_enterprise_policy(&policy(DataClassification::Public, Some(366))),
        Err(SessionError::Invalid(m)) if m.contains("365")
    ));
}

#[test]
fn governance_defaults_depend_on_the_role() {
    let svc = ShareService::with_access_control(BASE.into(), sharer_access());
    let data = serde_json::json!({"session_id": "s"});

    let admin_policy = svc
        .apply_governance_policies(&admin(), &data, None)
        .unwrap();
    assert_eq!(admin_policy.max_expiration_days, Some(365));
    assert_eq!(
        admin_policy.data_classification,
        DataClassification::Confidential
    );

    let user_policy = svc
        .apply_governance_policies(&principal("s", &["sharer"]), &data, None)
        .unwrap();
    assert_eq!(user_policy.max_expiration_days, Some(90));
    assert_eq!(
        user_policy.data_classification,
        DataClassification::Internal
    );
    assert!(user_policy.compliance_logging);

    assert!(matches!(
        svc.apply_governance_policies(&principal("n", &["user"]), &data, None),
        Err(SessionError::PermissionDenied(_))
    ));
}

#[test]
fn governance_flags_sensitive_content_and_honours_requested_policy() {
    let svc = ShareService::with_access_control(BASE.into(), sharer_access());
    let sharer = principal("s", &["sharer"]);

    let sensitive = serde_json::json!({"content": "my password is hunter2"});
    let p = svc
        .apply_governance_policies(&sharer, &sensitive, None)
        .unwrap();
    assert_eq!(p.data_classification, DataClassification::Confidential);
    assert!(p.requires_approval);

    let requested = EnterpriseSharingPolicy {
        max_expiration_days: Some(10),
        requires_approval: false,
        allowed_domains: vec!["corp.test".into()],
        compliance_logging: false,
        data_classification: DataClassification::Public,
    };
    let p = svc
        .apply_governance_policies(&sharer, &serde_json::json!({}), Some(&requested))
        .unwrap();
    assert_eq!(p.max_expiration_days, Some(10));
    assert_eq!(p.allowed_domains, vec!["corp.test"]);
    assert!(!p.compliance_logging);
    assert_eq!(p.data_classification, DataClassification::Public);

    let too_long = EnterpriseSharingPolicy {
        max_expiration_days: Some(91),
        ..requested.clone()
    };
    assert!(matches!(
        svc.apply_governance_policies(&sharer, &serde_json::json!({}), Some(&too_long)),
        Err(SessionError::Invalid(m)) if m.contains("90")
    ));

    let restricted = EnterpriseSharingPolicy {
        data_classification: DataClassification::Restricted,
        ..requested
    };
    assert!(matches!(
        svc.apply_governance_policies(&sharer, &serde_json::json!({}), Some(&restricted)),
        Err(SessionError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn enterprise_mode_encrypts_session_data_and_applies_governance() {
    let storage = Arc::new(MemoryAuditStorage::new());
    let mut svc = ShareService::with_enterprise_features(
        BASE.into(),
        Arc::new(AuditLogger::new(storage.clone())),
        Arc::new(AccessControl::new()),
    );
    assert!(!svc.has_enterprise_features(), "needs a key manager too");
    svc.set_key_manager(KeyManager::new("share-test-password").unwrap());
    assert!(svc.has_enterprise_features());

    let share = svc
        .generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    assert!(share.encrypted_session_data.is_some());
    let p = share.policy.clone().unwrap();
    assert_eq!(p.max_expiration_days, Some(365));
    assert!(
        share.expires_at.is_some(),
        "governance default expiry applies"
    );

    let records = storage
        .query_records(AuditQuery::default(), 10)
        .await
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].metadata["encryption_used"], true);
    assert_eq!(records[0].metadata["governance_applied"], true);
    assert_eq!(records[0].metadata["policy_applied"], true);

    let cloned = svc.clone();
    assert!(
        !cloned.has_enterprise_features(),
        "clones drop the key manager"
    );
}

#[tokio::test]
async fn full_share_lifecycle_is_audited() {
    let storage = Arc::new(MemoryAuditStorage::new());
    let svc =
        ShareService::with_audit_logging(BASE.into(), Arc::new(AuditLogger::new(storage.clone())));
    let s = session_with_data();
    let share = svc
        .generate_share_link(&s.id, perms(true, true), None, &admin())
        .await
        .unwrap();
    svc.get_share(&share.id).await.unwrap();
    svc.import_shared_session(&share.id, &s, Some("imp".into()))
        .await
        .unwrap();
    svc.revoke_share(&share.id, Some("rev".into()))
        .await
        .unwrap();

    assert_eq!(
        actions(&storage).await,
        vec![
            "session_imported",
            "share_accessed",
            "share_accessed",
            "share_created",
            "share_revoked"
        ]
    );
    let revoked = storage
        .query_records(AuditQuery::default(), 10)
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.action == "share_revoked")
        .unwrap();
    assert_eq!(revoked.user_id.as_deref(), Some("rev"));
    assert_eq!(revoked.resource, format!("share:{}", share.id));
}

#[tokio::test]
async fn setters_replace_base_url_and_audit_logger() {
    let mut svc = ShareService::new();
    svc.set_base_url("https://other.example.test".into());
    let storage = Arc::new(MemoryAuditStorage::new());
    svc.set_audit_logger(Arc::new(AuditLogger::new(storage.clone())));
    let share = svc
        .generate_share_link("A", perms(true, true), None, &admin())
        .await
        .unwrap();
    assert!(share
        .share_url
        .unwrap()
        .starts_with("https://other.example.test/share/"));
    assert_eq!(actions(&storage).await, vec!["share_created"]);
}

#[test]
fn share_types_serialize_round_trip() {
    let p = policy(DataClassification::Confidential, Some(7));
    let back: EnterpriseSharingPolicy =
        serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(back.data_classification, DataClassification::Confidential);
    assert_eq!(back.max_expiration_days, Some(7));
}

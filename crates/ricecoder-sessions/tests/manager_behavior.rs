//! Lifecycle behavior of `SessionManager`, persisted only into tempdirs.

use std::collections::HashMap;

use chrono::Duration;
use ricecoder_security::access_control::Principal;
use ricecoder_sessions::{
    BusEvent, Message, MessageRole, SessionContext, SessionError, SessionEvent, SessionManager,
    SessionMode, SessionStore, SharePermissions, TokenLimitStatus,
};
use tempfile::TempDir;

const MODEL: &str = "test-model-without-pricing";

fn ctx() -> SessionContext {
    SessionContext::new("test".into(), MODEL.into(), SessionMode::Chat)
}

fn memory_manager(limit: usize) -> SessionManager {
    SessionManager::with_store(limit, None)
}

fn stored_manager(limit: usize) -> (TempDir, SessionManager) {
    let tmp = tempfile::tempdir().unwrap();
    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    (tmp, SessionManager::with_store(limit, Some(store)))
}

fn principal(id: &str, role: &str) -> Principal {
    Principal {
        id: id.into(),
        roles: vec![role.into()],
        attributes: HashMap::new(),
    }
}

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[test]
fn first_session_becomes_active_and_limit_is_enforced() {
    let mut m = memory_manager(2);
    assert_eq!(m.session_limit(), 2);
    assert!(m.active_session_id().is_none());
    assert!(matches!(
        m.get_active_session(),
        Err(SessionError::Invalid(_))
    ));

    let a = m.create_session("a".into(), ctx()).unwrap();
    assert_eq!(m.active_session_id(), Some(a.id.as_str()));
    let b = m.create_session("b".into(), ctx()).unwrap();
    assert_eq!(m.active_session_id(), Some(a.id.as_str()), "stays on first");
    assert!(m.is_limit_reached());
    assert_eq!(m.session_count(), 2);

    let err = m.create_session("c".into(), ctx()).unwrap_err();
    assert!(matches!(err, SessionError::LimitReached { max: 2 }));
    assert_eq!(m.list_sessions().len(), 2);

    let switched = m.switch_session(&b.id).unwrap();
    assert_eq!(switched.id, b.id);
    assert_eq!(m.get_active_session().unwrap().name, "b");
}

#[test]
fn switching_to_unknown_session_fails_and_keeps_active() {
    let mut m = memory_manager(3);
    let a = m.create_session("a".into(), ctx()).unwrap();
    assert!(matches!(
        m.switch_session("zzz"),
        Err(SessionError::NotFound(id)) if id == "zzz"
    ));
    assert_eq!(m.active_session_id(), Some(a.id.as_str()));
}

#[test]
fn deleting_the_active_session_picks_another_or_none() {
    let mut m = memory_manager(3);
    let a = m.create_session("a".into(), ctx()).unwrap();
    let b = m.create_session("b".into(), ctx()).unwrap();
    m.close_session(&a.id).unwrap();
    assert_eq!(m.active_session_id(), Some(b.id.as_str()));
    assert!(matches!(
        m.get_session(&a.id),
        Err(SessionError::NotFound(_))
    ));
    m.delete_session(&b.id).unwrap();
    assert!(m.active_session_id().is_none());
    assert!(matches!(
        m.delete_session(&b.id),
        Err(SessionError::NotFound(_))
    ));
}

#[test]
fn update_session_replaces_stored_copy_and_requires_existence() {
    let mut m = memory_manager(3);
    let mut s = m.create_session("old".into(), ctx()).unwrap();
    s.name = "new".into();
    s.history.push(Message::new(MessageRole::User, "hi".into()));
    m.update_session(s.clone()).unwrap();
    let got = m.get_session(&s.id).unwrap();
    assert_eq!(got.name, "new");
    assert_eq!(got.history.len(), 1);

    let mut stranger = s;
    stranger.id = "stranger".into();
    assert!(matches!(
        m.update_session(stranger),
        Err(SessionError::NotFound(_))
    ));
}

#[tokio::test]
async fn lifecycle_publishes_bus_events_in_order() {
    let mut m = memory_manager(3);
    let mut rx = m.event_bus().subscribe();
    let s = m.create_session("a".into(), ctx()).unwrap();
    m.update_session(s.clone()).unwrap();
    m.touch(&s.id).unwrap();
    m.delete_session(&s.id).unwrap();

    let mut seen = Vec::new();
    for _ in 0..4 {
        match rx.recv().await.unwrap() {
            BusEvent::Session(e) => seen.push(e),
            other => panic!("unexpected {other:?}"),
        }
    }
    let id = s.id;
    assert_eq!(
        seen,
        vec![
            SessionEvent::Created {
                session_id: id.clone()
            },
            SessionEvent::Updated {
                session_id: id.clone()
            },
            SessionEvent::Updated {
                session_id: id.clone()
            },
            SessionEvent::Deleted { session_id: id },
        ]
    );
}

#[test]
fn touch_and_title_update_bump_updated_at() {
    let mut m = memory_manager(3);
    let s = m.create_session("t".into(), ctx()).unwrap();
    let before = s.updated_at;
    m.touch(&s.id).unwrap();
    let touched = m.get_session(&s.id).unwrap().updated_at;
    assert!(touched >= before);

    m.update_session_title(&s.id, "Renamed".into()).unwrap();
    let after = m.get_session(&s.id).unwrap();
    assert_eq!(after.name, "Renamed");
    assert!(after.updated_at >= touched);

    assert!(matches!(m.touch("x"), Err(SessionError::NotFound(_))));
    assert!(matches!(
        m.update_session_title("x", "n".into()),
        Err(SessionError::NotFound(_))
    ));
}

#[test]
fn token_usage_accumulates_with_default_pricing() {
    let mut m = memory_manager(3);
    let s = m.create_session("tok".into(), ctx()).unwrap();
    assert!(matches!(
        m.get_active_session_token_usage(),
        Ok(u) if u.total_tokens == 0
    ));
    m.record_prompt_tokens(&s.id, 1000).unwrap();
    m.record_completion_tokens(&s.id, 500).unwrap();
    let usage = m.get_session_token_usage(&s.id).unwrap();
    assert_eq!(usage.prompt_tokens, 1000);
    assert_eq!(usage.completion_tokens, 500);
    assert_eq!(usage.total_tokens, 1500);
    assert_eq!(usage.model, MODEL);
    assert_eq!(usage.token_limit, 4096);
    // default pricing: 1500 / 1M input, 2000 / 1M output
    let expected = 1000.0 / 1e6 * 1500.0 + 500.0 / 1e6 * 2000.0;
    assert!((usage.estimated_cost - expected).abs() < 1e-9);
    assert_eq!(
        m.get_active_session_token_usage().unwrap().total_tokens,
        1500
    );
}

#[test]
fn token_calls_for_unknown_sessions_fail() {
    let mut m = memory_manager(3);
    assert!(m.record_prompt_tokens("nope", 1).is_err());
    assert!(m.record_completion_tokens("nope", 1).is_err());
    assert!(m.get_session_token_usage("nope").is_err());
    assert!(m.check_session_token_limits("nope").is_err());
    assert!(matches!(
        m.get_active_session_token_usage(),
        Err(SessionError::Invalid(_))
    ));
    assert!(m.estimate_tokens_for_active_session("hi").is_err());
}

#[test]
fn unknown_model_has_unknown_limit_status_and_default_output_budget() {
    let mut m = memory_manager(3);
    let s = m.create_session("u".into(), ctx()).unwrap();
    assert_eq!(
        m.check_session_token_limits(&s.id).unwrap(),
        TokenLimitStatus::Unknown
    );
    assert!(!m.is_session_overflow(&s.id, usize::MAX / 4, 0, 0).unwrap());
    assert_eq!(
        m.get_max_output_tokens(&s.id).unwrap(),
        ricecoder_sessions::OUTPUT_TOKEN_MAX
    );
    assert!(m.is_session_overflow("nope", 0, 0, 0).is_err());
    assert!(m.get_max_output_tokens("nope").is_err());
}

#[test]
fn estimating_tokens_counts_characters_and_uses_the_given_model() {
    let mut m = memory_manager(3);
    let s = m.create_session("e".into(), ctx()).unwrap();
    let est = m.estimate_tokens_for_active_session("hello world").unwrap();
    assert_eq!(est.model, MODEL);
    assert_eq!(est.characters, 11);
    assert_eq!(est.tokens, 2);
    assert!(
        est.estimated_cost.is_none(),
        "no pricing for the test model"
    );
    let est = m
        .estimate_tokens_with_model("hello world", "other")
        .unwrap();
    assert_eq!(est.model, "other");
    let _ = s;
}

fn titled(m: &mut SessionManager, name: &str, texts: &[&str]) -> String {
    let mut s = m.create_session(name.into(), ctx()).unwrap();
    for t in texts {
        s.history.push(Message::new(MessageRole::User, (*t).into()));
    }
    m.update_session(s.clone()).unwrap();
    s.id
}

#[test]
fn explicit_names_are_used_as_titles() {
    let mut m = memory_manager(10);
    let id = titled(&mut m, "My Work", &["fix bug"]);
    assert_eq!(m.generate_session_title(&id).unwrap(), "My Work");
}

#[test]
fn untitled_session_titles_follow_content_topics() {
    let mut m = memory_manager(10);
    let empty = titled(&mut m, "Untitled", &[]);
    assert_eq!(m.generate_session_title(&empty).unwrap(), "Empty Session");

    let cases = [
        ("There is an error in main", "Bug Fix Session"),
        ("please implement login", "Feature Development Session"),
        ("refactor the parser", "Code Refactoring Session"),
        ("run the testing suite", "Testing Session"),
        ("write the readme", "Documentation Session"),
    ];
    for (text, expected) in cases {
        let id = titled(&mut m, "Untitled", &[text]);
        assert_eq!(m.generate_session_title(&id).unwrap(), expected, "{text}");
    }

    let plain = titled(&mut m, "", &["hello there"]);
    assert_eq!(m.generate_session_title(&plain).unwrap(), "hello there");
}

#[test]
fn titles_mention_tools_when_present() {
    let mut m = memory_manager(10);
    let mut s = m.create_session("Untitled".into(), ctx()).unwrap();
    let mut msg = Message::new_empty(MessageRole::Assistant);
    msg.add_tool_invocation("grep", serde_json::json!({}));
    s.history.push(msg);
    m.update_session(s.clone()).unwrap();
    assert_eq!(m.generate_session_title(&s.id).unwrap(), "Tool Usage: grep");

    let mut msg = Message::new(MessageRole::User, "fix the bug".into());
    msg.add_tool_result(
        "bash",
        serde_json::json!(1),
        ricecoder_sessions::ToolStatus::Complete,
        1,
    );
    s.history.push(msg);
    m.update_session(s.clone()).unwrap();
    let title = m.generate_session_title(&s.id).unwrap();
    assert!(title.starts_with("Bug Fix with "), "{title}");
}

#[test]
fn long_first_message_titles_are_truncated_with_ellipsis() {
    let mut m = memory_manager(10);
    let long = "x".repeat(80);
    let id = titled(&mut m, "Untitled", &[&long]);
    let title = m.generate_session_title(&id).unwrap();
    assert_eq!(title, format!("{}...", "x".repeat(47)));
}

#[test]
fn summary_collects_topics_tools_and_files() {
    let mut m = memory_manager(10);
    let mut s = m.create_session("Sum".into(), ctx()).unwrap();
    s.history
        .push(Message::new(MessageRole::User, "fix this error".into()));
    s.history
        .push(Message::new(MessageRole::User, "add the feature".into()));
    s.history
        .push(Message::new(MessageRole::User, "optimize it".into()));
    s.history
        .push(Message::new(MessageRole::User, "write testing docs".into()));
    let mut with_tools = Message::new_empty(MessageRole::Assistant);
    with_tools.add_tool_invocation("grep", serde_json::json!({}));
    with_tools.add_tool_result(
        "cat",
        serde_json::json!(null),
        ricecoder_sessions::ToolStatus::Complete,
        1,
    );
    with_tools
        .parts
        .push(ricecoder_sessions::MessagePart::FileReference(
            ricecoder_sessions::FileReferencePart {
                path: "src/a.rs".into(),
                size: 1,
                content: None,
                line_range: None,
            },
        ));
    s.history.push(with_tools);
    m.update_session(s.clone()).unwrap();

    let summary = m.generate_session_summary(&s.id).unwrap();
    assert_eq!(summary.session_id, s.id);
    assert_eq!(summary.title, "Sum");
    assert_eq!(summary.message_count, 5);
    assert_eq!(
        summary.topics,
        vec![
            "Bug Fixes",
            "Code Refactoring",
            "Feature Development",
            "Testing"
        ]
    );
    assert!(summary.tools_used.contains("grep") && summary.tools_used.contains("cat"));
    assert!(summary
        .files_modified
        .contains(std::path::Path::new("src/a.rs")));
    assert!(summary.duration >= Duration::zero());
    assert!(m.generate_session_summary("nope").is_err());
}

#[test]
fn fork_truncates_history_at_the_message_and_tracks_children() {
    let mut m = memory_manager(10);
    let mut s = m.create_session("parent".into(), ctx()).unwrap();
    for t in ["one", "two", "three"] {
        s.history.push(Message::new(MessageRole::User, t.into()));
    }
    m.update_session(s.clone()).unwrap();
    let mid = s.history[1].id.clone();

    let child = m.fork(&s.id, Some(&mid)).unwrap();
    assert_ne!(child.id, s.id);
    assert_eq!(child.name, "parent (fork)");
    assert_eq!(child.history.len(), 2);
    assert_eq!(child.history[1].content(), "two");

    let full = m.fork(&s.id, None).unwrap();
    assert_eq!(full.history.len(), 3);

    let kids = m.children(&s.id).unwrap();
    assert_eq!(kids.len(), 2);
    assert!(kids.iter().any(|k| k.id == child.id));
    assert!(m.children(&child.id).unwrap().is_empty());
    assert!(m.get_session_token_usage(&child.id).is_ok());

    assert!(matches!(
        m.fork(&s.id, Some("missing-message")),
        Err(SessionError::NotFound(msg)) if msg.contains("missing-message")
    ));
    assert!(matches!(m.fork("x", None), Err(SessionError::NotFound(_))));

    m.delete_session(&s.id).unwrap();
    assert!(m.children(&s.id).unwrap().is_empty());
}

#[tokio::test]
async fn diff_with_snapshots_disabled_is_empty() {
    let mut m = memory_manager(3);
    let s = m.create_session("d".into(), ctx()).unwrap();
    assert_eq!(m.diff(&s.id).await.unwrap(), "");
    assert!(m.diff("nope").await.is_err());
    let _ = m.snapshot_manager();
}

#[tokio::test]
async fn share_unshare_round_trip_respects_roles() {
    let mut m = memory_manager(3);
    let s = m.create_session("sh".into(), ctx()).unwrap();
    let perms = SharePermissions {
        read_only: true,
        include_history: true,
        include_context: false,
    };
    let share = m
        .share(
            &s.id,
            perms.clone(),
            Some(Duration::hours(1)),
            &principal("a", "admin"),
        )
        .await
        .unwrap();
    assert_eq!(share.session_id, s.id);
    assert!(share.expires_at.is_some());
    assert_eq!(m.get_share(&share.id).await.unwrap().id, share.id);
    assert_eq!(m.share_service().list_shares().unwrap().len(), 1);

    m.unshare(&share.id, Some("a".into())).await.unwrap();
    assert!(matches!(
        m.get_share(&share.id).await,
        Err(SessionError::ShareNotFound(_))
    ));
    assert!(matches!(
        m.unshare(&share.id, None).await,
        Err(SessionError::ShareNotFound(_))
    ));

    assert!(matches!(
        m.share("missing", perms.clone(), None, &principal("a", "admin"))
            .await,
        Err(SessionError::NotFound(_))
    ));
    assert!(matches!(
        m.share(&s.id, perms, None, &principal("u", "user")).await,
        Err(SessionError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn created_sessions_are_persisted_and_reloaded_by_a_new_manager() {
    let (tmp, mut m) = stored_manager(5);
    let mut s = m.create_session("durable".into(), ctx()).unwrap();
    s.history
        .push(Message::new(MessageRole::User, "remember me".into()));
    m.update_session(s.clone()).unwrap();
    settle().await;
    assert!(tmp
        .path()
        .join("sessions")
        .join(format!("{}.json", s.id))
        .is_file());
    drop(m);

    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    let reloaded = SessionManager::with_store(5, Some(store));
    assert_eq!(reloaded.session_count(), 1);
    assert_eq!(reloaded.active_session_id(), Some(s.id.as_str()));
    let got = reloaded.get_session(&s.id).unwrap();
    assert_eq!(got.history[0].content(), "remember me");
    assert!(reloaded.get_session_token_usage(&s.id).is_ok());
}

#[tokio::test]
async fn deleting_archives_the_persisted_file() {
    let (tmp, mut m) = stored_manager(5);
    let s = m.create_session("bye".into(), ctx()).unwrap();
    settle().await;
    m.delete_session(&s.id).unwrap();
    settle().await;
    assert!(!tmp
        .path()
        .join("sessions")
        .join(format!("{}.json", s.id))
        .exists());
    assert!(tmp
        .path()
        .join("archive")
        .join(format!("{}.json", s.id))
        .is_file());
}

#[tokio::test]
async fn renames_and_touches_are_persisted() {
    let (tmp, mut m) = stored_manager(5);
    let s = m.create_session("n1".into(), ctx()).unwrap();
    m.update_session_title(&s.id, "n2".into()).unwrap();
    settle().await;
    let raw = std::fs::read_to_string(tmp.path().join("sessions").join(format!("{}.json", s.id)))
        .unwrap();
    assert!(raw.contains("\"n2\""));
}

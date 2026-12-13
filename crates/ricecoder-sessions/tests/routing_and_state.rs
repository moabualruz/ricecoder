//! Router, TUI session store, history and integration facade behavior.

use ricecoder_sessions::{
    HistoryManager, Message, MessageRole, SessionContext, SessionError, SessionIntegration,
    SessionManager, SessionMode, SessionRouter, TokenLimitStatus, TuiSessionManager,
};

const MODEL: &str = "routing-test-model";

fn ctx() -> SessionContext {
    SessionContext::new("p".into(), MODEL.into(), SessionMode::Chat)
}

// ---------- SessionRouter ----------

#[test]
fn router_first_session_is_active_and_messages_route_to_it() {
    let mut r = SessionRouter::default();
    assert!(r.active_session_id().is_none());
    assert!(matches!(
        r.route_to_active_session("hi"),
        Err(SessionError::Invalid(_))
    ));
    assert!(matches!(
        r.get_active_session(),
        Err(SessionError::Invalid(_))
    ));
    assert!(matches!(
        r.get_active_session_token_usage(),
        Err(SessionError::Invalid(_))
    ));

    let a = r.create_session("a".into(), ctx()).unwrap();
    let b = r.create_session("b".into(), ctx()).unwrap();
    assert_eq!(r.active_session_id(), Some(a.id.as_str()));
    assert_eq!(r.session_count(), 2);
    assert_eq!(r.list_sessions().len(), 2);

    let routed = r.route_to_active_session("hello world").unwrap();
    assert_eq!(routed, a.id);
    let stored = r.get_session(&a.id).unwrap();
    assert_eq!(stored.history.len(), 1);
    assert_eq!(stored.history[0].role, MessageRole::User);
    assert_eq!(stored.history[0].metadata.tokens, Some(2));
    assert!(r.get_session(&b.id).unwrap().history.is_empty());

    let msg_id = stored.history[0].id.clone();
    assert_eq!(
        r.get_message_session(&msg_id).as_deref(),
        Some(a.id.as_str())
    );
    assert!(r.verify_message_in_session(&msg_id, &a.id));
    assert!(!r.verify_message_in_session(&msg_id, &b.id));
    assert!(!r.verify_message_in_session("ghost", &a.id));
    assert!(r.get_message_session("ghost").is_none());

    let usage = r.get_active_session_token_usage().unwrap();
    assert_eq!(usage.prompt_tokens, 2);
}

#[test]
fn router_can_target_and_switch_sessions() {
    let mut r = SessionRouter::new();
    let a = r.create_session("a".into(), ctx()).unwrap();
    let b = r.create_session("b".into(), ctx()).unwrap();

    r.route_to_session(&b.id, "to b").unwrap();
    assert_eq!(r.get_session(&b.id).unwrap().history.len(), 1);
    assert!(r.get_session(&a.id).unwrap().history.is_empty());
    assert!(matches!(
        r.route_to_session("nope", "x"),
        Err(SessionError::NotFound(_))
    ));

    r.switch_session(&b.id).unwrap();
    assert_eq!(r.get_active_session().unwrap().id, b.id);
    assert!(r.switch_session("nope").is_err());
    assert_eq!(r.active_session_id(), Some(b.id.as_str()));
}

#[test]
fn router_records_completions_as_assistant_messages() {
    let mut r = SessionRouter::new();
    let a = r.create_session("a".into(), ctx()).unwrap();
    r.route_to_session(&a.id, "question").unwrap();
    r.record_completion(&a.id, "an answer").unwrap();

    let s = r.get_session(&a.id).unwrap();
    assert_eq!(s.history.len(), 2);
    assert_eq!(s.history[1].role, MessageRole::Assistant);
    assert_eq!(s.history[1].content(), "an answer");
    let usage = r.get_session_token_usage(&a.id).unwrap();
    assert!(usage.prompt_tokens > 0 && usage.completion_tokens > 0);
    assert_eq!(
        usage.total_tokens,
        usage.prompt_tokens + usage.completion_tokens
    );

    assert!(r.record_completion("nope", "x").is_err());
    assert!(r.get_session_token_usage("nope").is_err());
    assert_eq!(
        r.check_session_token_limits(&a.id).unwrap(),
        TokenLimitStatus::Unknown
    );
}

#[test]
fn router_update_and_delete_rules() {
    let mut r = SessionRouter::new();
    let a = r.create_session("a".into(), ctx()).unwrap();
    let b = r.create_session("b".into(), ctx()).unwrap();
    let msg_session = r.route_to_session(&a.id, "keep").unwrap();
    let msg_id = r.get_session(&msg_session).unwrap().history[0].id.clone();

    let mut renamed = r.get_session(&a.id).unwrap();
    renamed.name = "renamed".into();
    r.update_session(renamed).unwrap();
    assert_eq!(r.get_session(&a.id).unwrap().name, "renamed");
    let mut stranger = r.get_session(&b.id).unwrap();
    stranger.id = "stranger".into();
    assert!(r.update_session(stranger).is_err());

    r.delete_session(&a.id).unwrap();
    assert!(r.get_message_session(&msg_id).is_none());
    assert_eq!(r.active_session_id(), Some(b.id.as_str()));
    assert!(matches!(
        r.delete_session(&a.id),
        Err(SessionError::NotFound(_))
    ));
    r.delete_session(&b.id).unwrap();
    assert!(r.active_session_id().is_none());
}

// ---------- TuiSessionManager ----------

#[test]
fn tui_sessions_get_sequential_ids_and_accumulate_content() {
    let mut m = TuiSessionManager::default();
    assert!(!m.has_sessions());
    let a = m.create_session("first".into()).unwrap();
    let b = m.create_session("second".into()).unwrap();
    assert_eq!((a.as_str(), b.as_str()), ("session-1", "session-2"));
    assert_eq!(m.session_count(), 2);
    assert!(m.has_sessions());

    m.add_content_to_session(&a, "line one").unwrap();
    m.add_content_to_session(&a, "line two").unwrap();
    assert_eq!(m.get_session_content(&a).unwrap(), "line one\nline two\n");
    assert_eq!(m.get_session_content(&b).unwrap(), "");
    assert!(m.get_session_content("zzz").is_none());

    m.rename_session(&a, "renamed".into()).unwrap();
    let data = m.get_session_data(&a).unwrap();
    assert_eq!(data.name, "renamed");
    assert_eq!(data.id, a);
    assert!(data.modified_at >= data.created_at);

    let mut names = m.all_session_names();
    names.sort();
    assert_eq!(names, vec!["renamed", "second"]);
    let mut ids = m.all_session_ids();
    ids.sort();
    assert_eq!(ids, vec!["session-1", "session-2"]);
}

#[test]
fn tui_missing_sessions_report_not_found() {
    let mut m = TuiSessionManager::new();
    assert!(matches!(
        m.delete_session("x"),
        Err(SessionError::NotFound(_))
    ));
    assert!(m.rename_session("x", "n".into()).is_err());
    assert!(m.add_content_to_session("x", "c").is_err());
    let id = m.create_session("s".into()).unwrap();
    m.delete_session(&id).unwrap();
    assert!(!m.has_sessions());
    let _ = m.create_session("t".into()).unwrap();
    m.clear_all_sessions();
    assert_eq!(m.session_count(), 0);
}

// ---------- HistoryManager ----------

fn msg(text: &str) -> Message {
    Message::new(MessageRole::User, text.into())
}

#[test]
fn history_orders_by_timestamp_and_returns_recent_messages() {
    let mut h = HistoryManager::new();
    assert_eq!(h.max_size(), None);
    let mut late = msg("late");
    let mut early = msg("early");
    early.timestamp = late.timestamp - chrono::Duration::seconds(10);
    late.timestamp = early.timestamp + chrono::Duration::seconds(10);
    h.add_message(late);
    h.add_message(early);
    let all: Vec<String> = h.get_all_messages().iter().map(|m| m.content()).collect();
    assert_eq!(all, vec!["early", "late"]);

    assert!(h.get_recent_messages(0).is_empty());
    assert_eq!(h.get_recent_messages(1)[0].content(), "late");
    assert_eq!(h.get_recent_messages(50).len(), 2);
    assert_eq!(h.message_count(), 2);
}

#[test]
fn history_search_is_case_insensitive() {
    let mut h = HistoryManager::default();
    h.add_message(msg("Fix the Parser"));
    h.add_message(msg("unrelated"));
    let hits = h.search_by_content("parser");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].content(), "Fix the Parser");
    assert!(h.search_by_content("absent").is_empty());
}

#[test]
fn bounded_history_drops_the_oldest_messages() {
    let mut h = HistoryManager::with_max_size(2);
    assert_eq!(h.max_size(), Some(2));
    let base = chrono::Utc::now();
    for (i, t) in ["a", "b", "c"].iter().enumerate() {
        let mut m = msg(t);
        m.timestamp = base + chrono::Duration::seconds(i as i64);
        h.add_message(m);
    }
    let kept: Vec<String> = h.get_all_messages().iter().map(|m| m.content()).collect();
    assert_eq!(kept, vec!["b", "c"]);
    h.clear();
    assert_eq!(h.message_count(), 0);
}

// ---------- SessionIntegration ----------

fn integration(limit: usize) -> SessionIntegration {
    SessionIntegration {
        manager: SessionManager::with_store(limit, None),
    }
}

#[test]
fn integration_delegates_session_management() {
    let mut i = integration(2);
    assert!(i.active_session_id().is_none());
    assert!(i.get_active_session().is_err());
    let a = i.create_session("a".into(), ctx()).unwrap();
    let b = i.create_session("b".into(), ctx()).unwrap();
    assert!(i.is_limit_reached());
    assert!(i.create_session("c".into(), ctx()).is_err());
    assert_eq!(i.session_count(), 2);
    assert_eq!(i.list_sessions().len(), 2);
    assert_eq!(i.active_session_id(), Some(a.id.as_str()));
    i.switch_session(&b.id).unwrap();
    assert_eq!(i.get_active_session().unwrap().id, b.id);
    assert_eq!(i.get_session(&a.id).unwrap().name, "a");
    i.delete_session(&b.id).unwrap();
    assert_eq!(i.session_count(), 1);
    assert!(i.switch_session(&b.id).is_err());
}

#[test]
fn integration_adds_messages_with_token_metadata() {
    let mut i = integration(3);
    assert!(i.add_message_to_active("hello").is_err());
    let a = i.create_session("a".into(), ctx()).unwrap();
    assert_eq!(i.add_message_to_active("hello world").unwrap(), a.id);
    let s = i.get_session(&a.id).unwrap();
    assert_eq!(s.history.len(), 1);
    assert_eq!(s.history[0].metadata.tokens, Some(2));
    assert_eq!(i.get_active_session_token_usage().unwrap().prompt_tokens, 2);

    assert_eq!(i.add_message_to_session(&a.id, "second").unwrap(), a.id);
    assert_eq!(i.get_session(&a.id).unwrap().history.len(), 2);
    assert!(i.add_message_to_session("nope", "x").is_err());

    i.record_completion_tokens(7).unwrap();
    assert_eq!(
        i.get_active_session_token_usage()
            .unwrap()
            .completion_tokens,
        7
    );
}

#[test]
fn integration_send_user_message_creates_a_default_session() {
    let mut i = integration(3);
    i.send_user_message("hello world").unwrap();
    assert_eq!(i.session_count(), 1);
    let s = i.get_active_session().unwrap();
    assert_eq!(s.name, "Default Session");
    assert_eq!(s.context.model, "gpt-4");
    assert!(i.get_active_session_token_usage().unwrap().prompt_tokens > 0);

    i.send_user_message("again").unwrap();
    assert_eq!(i.session_count(), 1, "reuses the existing session");
}

#[test]
fn integration_completion_tokens_without_a_session_is_a_no_op() {
    let mut i = integration(1);
    i.record_completion_tokens(5).unwrap();
    assert_eq!(i.session_count(), 0);
}

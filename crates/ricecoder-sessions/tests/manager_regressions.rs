//! Regression tests for defects found while testing `SessionManager`.

use ricecoder_sessions::{
    Message, MessageRole, SessionContext, SessionManager, SessionMode, SessionStore,
};

fn ctx() -> SessionContext {
    SessionContext::new(
        "test".into(),
        "test-model-without-pricing".into(),
        SessionMode::Chat,
    )
}

async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[test]
fn multibyte_first_message_titles_do_not_panic() {
    let mut m = SessionManager::with_store(10, None);
    let mut s = m.create_session("Untitled".into(), ctx()).unwrap();
    s.history
        .push(Message::new(MessageRole::User, "\u{e9}".repeat(60)));
    m.update_session(s.clone()).unwrap();
    let title = m.generate_session_title(&s.id).unwrap();
    assert!(title.ends_with("..."));
    assert!(title.chars().count() <= 50);
}

#[tokio::test]
async fn forked_sessions_are_persisted() {
    let tmp = tempfile::tempdir().unwrap();
    let store =
        SessionStore::with_dirs(tmp.path().join("sessions"), tmp.path().join("archive")).unwrap();
    let mut m = SessionManager::with_store(5, Some(store));
    let s = m.create_session("p".into(), ctx()).unwrap();
    let child = m.fork(&s.id, None).unwrap();
    settle().await;
    assert!(
        tmp.path()
            .join("sessions")
            .join(format!("{}.json", child.id))
            .is_file(),
        "a forked session must survive a restart"
    );
}

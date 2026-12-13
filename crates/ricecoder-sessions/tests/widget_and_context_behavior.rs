//! Session tab widget, widget-backed manager, and the context manager.

use ricecoder_sessions::session_manager::SessionManager as WidgetSessionManager;
use ricecoder_sessions::sessions::{Session, SessionDisplayMode, SessionStatus, SessionWidget};
use ricecoder_sessions::{ContextManager, SessionContext, SessionError, SessionMode};

fn widget_with(names: &[&str]) -> SessionWidget {
    let mut w = SessionWidget::default();
    for (i, n) in names.iter().enumerate() {
        w.add_session(Session::new(format!("id{i}"), n.to_string()));
    }
    w
}

#[test]
fn status_has_symbol_and_name_for_every_state() {
    use SessionStatus::*;
    let all = [Active, Idle, Dirty, Loading, Error];
    let names: Vec<_> = all.iter().map(|s| s.display_name()).collect();
    assert_eq!(names, vec!["Active", "Idle", "Dirty", "Loading", "Error"]);
    let mut symbols: Vec<_> = all.iter().map(|s| s.symbol()).collect();
    symbols.sort();
    symbols.dedup();
    assert_eq!(symbols.len(), 5, "symbols are distinct");
}

#[test]
fn session_dirty_clean_and_activity_tracking() {
    let mut s = Session::new("a".into(), "A".into());
    assert_eq!(s.status, SessionStatus::Idle);
    assert!(!s.has_changes);
    s.mark_dirty();
    assert!(s.has_changes);
    assert_eq!(s.status, SessionStatus::Dirty);
    s.mark_clean();
    assert!(!s.has_changes);
    assert_eq!(s.status, SessionStatus::Idle);

    s.set_status(SessionStatus::Error);
    s.has_changes = true;
    s.mark_clean();
    assert_eq!(s.status, SessionStatus::Error, "only Dirty reverts to Idle");

    assert_eq!(s.last_activity, 0);
    s.add_message();
    s.add_message();
    assert_eq!(s.message_count, 2);
    assert!(s.last_activity > 1_600_000_000);
}

#[test]
fn adding_sessions_selects_the_newest() {
    let w = widget_with(&["a", "b", "c"]);
    assert_eq!(w.selected_index(), 2);
    assert_eq!(w.current_session().unwrap().name, "c");
    assert_eq!(w.session_count(), 3);
    assert!(w.has_sessions());
    assert_eq!(w.session_ids(), vec!["id0", "id1", "id2"]);
    assert_eq!(w.session_names(), vec!["a", "b", "c"]);
    assert_eq!(w.find_session_index("id1"), Some(1));
    assert_eq!(w.find_session_index("zz"), None);
    assert_eq!(w.get_session("id0").unwrap().name, "a");
    assert!(w.get_session("zz").is_none());
}

#[test]
fn switching_marks_the_target_active() {
    let mut w = widget_with(&["a", "b"]);
    assert!(w.switch_to_session(0));
    assert_eq!(w.current_session().unwrap().status, SessionStatus::Active);
    assert!(!w.switch_to_session(9));
    assert_eq!(w.selected_index(), 0);
    assert!(w.switch_to_session_by_id("id1"));
    assert_eq!(w.selected_index(), 1);
    assert!(!w.switch_to_session_by_id("nope"));
}

#[test]
fn next_and_previous_wrap_around() {
    let mut w = widget_with(&["a", "b", "c"]);
    assert!(w.next_session());
    assert_eq!(w.selected_index(), 0);
    assert!(w.previous_session());
    assert_eq!(w.selected_index(), 2);
    assert!(w.previous_session());
    assert_eq!(w.selected_index(), 1);

    let mut empty = SessionWidget::new();
    assert!(!empty.next_session());
    assert!(!empty.previous_session());
}

#[test]
fn removing_sessions_keeps_the_selection_in_range() {
    let mut w = widget_with(&["a", "b", "c"]);
    assert!(w.remove_session(9).is_none());
    let removed = w.remove_session(2).unwrap();
    assert_eq!(removed.name, "c");
    assert_eq!(w.selected_index(), 1);
    w.remove_session(0).unwrap();
    w.remove_session(0).unwrap();
    assert!(!w.has_sessions());
    assert!(w.current_session().is_none());
}

#[test]
fn renaming_by_index_and_for_the_current_session() {
    let mut w = widget_with(&["a", "b"]);
    assert!(w.rename_session(0, "alpha".into()));
    assert!(!w.rename_session(5, "x".into()));
    assert!(w.rename_current_session("beta".into()));
    assert_eq!(w.session_names(), vec!["alpha", "beta"]);
    w.current_session_mut().unwrap().mark_dirty();
    assert!(w.get_session_mut("id1").unwrap().has_changes);
}

#[test]
fn display_mode_and_visibility_toggles() {
    let mut w = SessionWidget::default();
    assert_eq!(w.display_mode(), SessionDisplayMode::Tabs);
    w.toggle_display_mode();
    assert_eq!(w.display_mode(), SessionDisplayMode::List);
    w.toggle_display_mode();
    assert_eq!(w.display_mode(), SessionDisplayMode::Tabs);
    w.set_display_mode(SessionDisplayMode::List);
    assert_eq!(w.display_mode, SessionDisplayMode::List);

    assert!(w.is_visible());
    w.toggle_visibility();
    assert!(!w.is_visible());
    w.show();
    assert!(w.is_visible());
    w.hide();
    assert!(!w.is_visible());
}

#[test]
fn scrolling_is_bounded_and_windows_the_visible_sessions() {
    let mut w = SessionWidget::new();
    w.max_visible = 2;
    for i in 0..5 {
        w.add_session(Session::new(format!("id{i}"), format!("s{i}")));
    }
    w.scroll_up();
    assert_eq!(w.scroll_offset, 0);
    for _ in 0..10 {
        w.scroll_down();
    }
    assert_eq!(w.scroll_offset, 3, "5 sessions, 2 visible");
    let names: Vec<_> = w
        .visible_sessions()
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(names, vec!["s3", "s4"]);
    w.scroll_up();
    assert_eq!(w.scroll_offset, 2);

    w.clear();
    assert_eq!(
        (w.session_count(), w.selected_index(), w.scroll_offset),
        (0, 0, 0)
    );
}

#[test]
fn widget_manager_creates_renames_and_deletes_sessions() {
    let mut m = WidgetSessionManager::default();
    assert!(!m.has_sessions() && m.current_session_id().is_none());
    let a = m.create_session("first".into()).unwrap();
    let b = m.create_session("second".into()).unwrap();
    assert_eq!((a.as_str(), b.as_str()), ("session-1", "session-2"));
    assert_eq!(m.session_count(), 2);
    assert_eq!(m.current_session_id().as_deref(), Some("session-2"));
    assert_eq!(m.current_session_name().as_deref(), Some("second"));
    assert_eq!(m.get_session(&a).unwrap().status, SessionStatus::Active);

    m.rename_session(&a, "renamed".into()).unwrap();
    assert_eq!(m.get_session_data(&a).unwrap().name, "renamed");
    assert_eq!(m.all_session_names(), vec!["renamed", "second"]);
    assert_eq!(m.all_session_ids(), vec!["session-1", "session-2"]);

    m.switch_session(&a).unwrap();
    assert_eq!(m.current_session_id().as_deref(), Some("session-1"));
    assert_eq!(m.get_session(&a).unwrap().status, SessionStatus::Active);

    m.delete_session(&a).unwrap();
    assert!(m.get_session_data(&a).is_none());
    assert_eq!(m.session_count(), 1);
    assert_eq!(m.widget().session_count(), 1);
    m.widget_mut().hide();
    assert!(!m.widget().is_visible());
    m.clear_all_sessions();
    assert!(m.storage.is_empty() && !m.has_sessions());
}

#[test]
fn widget_manager_errors_on_unknown_sessions() {
    let mut m = WidgetSessionManager::new();
    assert!(m.delete_session("x").unwrap_err().to_string().contains("x"));
    assert!(m.rename_session("x", "n".into()).is_err());
    assert!(m.switch_session("x").is_err());
    assert!(m.mark_session_dirty("x").is_err());
    assert!(m.mark_session_clean("x").is_err());
    assert!(m.add_message_to_current("hi").is_err());
    assert!(m.get_session_content("x").is_none());
}

#[test]
fn widget_manager_accumulates_messages_and_dirty_state() {
    let mut m = WidgetSessionManager::new();
    let id = m.create_session("s".into()).unwrap();
    m.add_message_to_current("one").unwrap();
    m.add_message_to_current("two").unwrap();
    assert_eq!(m.get_session_content(&id).unwrap(), "one\ntwo\n");
    assert_eq!(m.get_session(&id).unwrap().message_count, 2);

    m.mark_session_dirty(&id).unwrap();
    assert_eq!(m.get_session(&id).unwrap().status, SessionStatus::Dirty);
    m.mark_session_clean(&id).unwrap();
    assert!(!m.get_session(&id).unwrap().has_changes);
}

// ---------- ContextManager ----------

fn ctx() -> SessionContext {
    SessionContext::new("p".into(), "m".into(), SessionMode::Code)
}

#[test]
fn context_operations_require_a_context() {
    let mut c = ContextManager::new();
    assert!(!c.is_set());
    assert!(matches!(c.get_context(), Err(SessionError::Invalid(_))));
    assert!(c.add_file("a".into()).is_err());
    assert!(c.remove_file("a").is_err());
    assert!(c.get_files().is_err());
    assert!(c.clear_files().is_err());
    assert!(c.set_project_path(None).is_err());
    assert!(c.get_project_path().is_err());
    assert!(c.has_file("a").is_err());
    assert!(c.switch_project("/x".into()).is_err());
    assert!(c.get_context_for_persistence().is_err());
}

#[test]
fn files_are_unique_and_removable() {
    let mut c = ContextManager::with_context(ctx());
    c.add_file("a.rs".into()).unwrap();
    c.add_file("a.rs".into()).unwrap();
    c.add_file("b.rs".into()).unwrap();
    assert_eq!(c.get_files().unwrap(), vec!["a.rs", "b.rs"]);
    assert!(c.has_file("b.rs").unwrap());
    c.remove_file("a.rs").unwrap();
    assert!(!c.has_file("a.rs").unwrap());
    c.clear_files().unwrap();
    assert!(c.get_files().unwrap().is_empty());
}

#[test]
fn switching_projects_resets_files_and_persistence_round_trips() {
    let mut c = ContextManager::default();
    c.set_context(ctx());
    c.add_file("a.rs".into()).unwrap();
    c.set_project_path(Some("/one".into())).unwrap();
    assert_eq!(c.get_project_path().unwrap().as_deref(), Some("/one"));

    c.switch_project("/two".into()).unwrap();
    assert_eq!(c.get_project_path().unwrap().as_deref(), Some("/two"));
    assert!(c.get_files().unwrap().is_empty());

    c.add_file("z".into()).unwrap();
    let saved = c.get_context_for_persistence().unwrap();
    let mut restored = ContextManager::new();
    restored.restore_from_persistence(saved);
    assert_eq!(restored.get_files().unwrap(), vec!["z"]);
    assert_eq!(restored.get_context().unwrap().model, "m");

    restored.clear();
    assert!(!restored.is_set());
}

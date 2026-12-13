use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{buffer::Buffer, layout::Rect};
use ricecoder_tui::textarea_widget::{Selection, TextAreaWidget, VimMode};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn type_str(w: &mut TextAreaWidget, s: &str) {
    for c in s.chars() {
        w.handle_key(key(KeyCode::Char(c)));
    }
}

#[test]
fn selection_range_normalizes_direction() {
    let fwd = Selection::new((0, 1), (2, 3));
    assert_eq!(fwd.range(), ((0, 1), (2, 3)));
    let back = Selection::new((2, 3), (0, 1));
    assert_eq!(back.range(), ((0, 1), (2, 3)));
    assert!(!fwd.is_empty());
    assert!(Selection::new((1, 1), (1, 1)).is_empty());
}

#[test]
fn new_widget_state_and_vim_mode() {
    let w = TextAreaWidget::new(false, 5);
    assert!(w.is_empty());
    assert_eq!(w.vim_mode(), VimMode::Insert);
    let mut v = TextAreaWidget::new(true, 5);
    assert_eq!(v.vim_mode(), VimMode::Normal);
    v.set_vim_mode(VimMode::VisualLine);
    assert_eq!(v.vim_mode(), VimMode::VisualLine);
    assert_eq!(TextAreaWidget::default().vim_mode(), VimMode::Insert);
}

#[test]
fn set_text_and_counts() {
    let mut w = TextAreaWidget::default();
    w.set_text("hello world\nsecond line");
    assert_eq!(w.text(), "hello world\nsecond line");
    assert_eq!(w.char_count(), 11 + 11 + 1);
    assert_eq!(w.word_count(), 4);
    assert!(!w.is_empty());
    w.set_text("");
    assert!(w.is_empty());
    assert_eq!(w.char_count(), 0);
    assert_eq!(w.word_count(), 0);
}

#[test]
fn char_count_counts_chars_not_bytes() {
    let mut w = TextAreaWidget::default();
    w.set_text("héllo");
    assert_eq!(w.char_count(), 5);
}

#[test]
fn clear_resets_text() {
    let mut w = TextAreaWidget::default();
    w.set_text("abc");
    w.clear();
    assert_eq!(w.text(), "");
    assert!(w.is_empty());
}

#[test]
fn typing_moves_cursor_and_edits() {
    let mut w = TextAreaWidget::default();
    type_str(&mut w, "abc");
    assert_eq!(w.text(), "abc");
    assert_eq!(w.cursor_position(), (0, 3));
    w.handle_key(key(KeyCode::Backspace));
    assert_eq!(w.text(), "ab");
    w.handle_key(key(KeyCode::Enter));
    type_str(&mut w, "z");
    assert_eq!(w.text(), "ab\nz");
    assert_eq!(w.cursor_position(), (1, 1));
    w.handle_key(key(KeyCode::Up));
    assert_eq!(w.cursor_position().0, 0);
    w.handle_key(key(KeyCode::Home));
    assert_eq!(w.cursor_position(), (0, 0));
    w.handle_key(key(KeyCode::End));
    assert_eq!(w.cursor_position(), (0, 2));
    w.handle_key(key(KeyCode::Left));
    w.handle_key(key(KeyCode::Delete));
    assert_eq!(w.text(), "a\nz");
    w.handle_key(key(KeyCode::Right));
    w.handle_key(key(KeyCode::Down));
    assert_eq!(w.cursor_position().0, 1);
}

#[test]
fn modifiers_are_forwarded_ctrl_a_moves_to_line_start() {
    let mut w = TextAreaWidget::default();
    type_str(&mut w, "hello");
    w.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert_eq!(w.cursor_position(), (0, 0));
    assert_eq!(w.text(), "hello");
}

#[test]
fn unmapped_keys_and_misc_keys_do_not_change_text() {
    let mut w = TextAreaWidget::default();
    type_str(&mut w, "ab");
    for code in [
        KeyCode::Esc,
        KeyCode::F(5),
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Insert,
        KeyCode::CapsLock,
    ] {
        w.handle_key(key(code));
    }
    assert_eq!(w.text(), "ab");
}

#[test]
fn undo_and_redo() {
    let mut w = TextAreaWidget::default();
    assert!(!w.undo());
    type_str(&mut w, "x");
    assert_eq!(w.text(), "x");
    assert!(w.undo());
    assert_eq!(w.text(), "");
    assert!(w.redo());
    assert_eq!(w.text(), "x");
}

#[test]
fn selection_lifecycle() {
    let mut w = TextAreaWidget::default();
    w.set_text("hello world");
    assert_eq!(w.selection(), None);
    w.update_selection();
    assert_eq!(w.selection(), None);
    w.start_selection();
    assert_eq!(w.selection(), Some(Selection::new((0, 0), (0, 0))));
    assert_eq!(w.selected_text(), None);
    w.widget_mut();
    w.set_selection(Some(Selection::new((0, 0), (0, 5))));
    assert_eq!(w.selected_text().as_deref(), Some("hello"));
    w.set_selection(Some(Selection::new((0, 11), (0, 6))));
    assert_eq!(w.selected_text().as_deref(), Some("world"));
    w.set_selection(Some(Selection::new((0, 6), (0, 12))));
    assert_eq!(w.selected_text(), None);
    w.clear_selection();
    assert_eq!(w.selection(), None);
}

#[test]
fn update_selection_tracks_cursor_in_visual_mode() {
    let mut w = TextAreaWidget::new(false, 5);
    w.set_text("abcdef");
    w.set_vim_mode(VimMode::Visual);
    w.start_selection();
    w.handle_key(key(KeyCode::Right));
    w.handle_key(key(KeyCode::Right));
    assert_eq!(w.selection(), Some(Selection::new((0, 0), (0, 2))));
    assert_eq!(w.selected_text().as_deref(), Some("ab"));
}

#[test]
fn multiline_selected_text() {
    let mut w = TextAreaWidget::default();
    w.set_text("one\ntwo\nthree");
    w.set_selection(Some(Selection::new((0, 1), (2, 2))));
    assert_eq!(w.selected_text().as_deref(), Some("ne\ntwo\nth"));
    w.set_selection(Some(Selection::new((2, 2), (0, 1))));
    assert_eq!(w.selected_text().as_deref(), Some("ne\ntwo\nth"));
    w.set_selection(Some(Selection::new((5, 0), (6, 0))));
    assert_eq!(w.selected_text(), None);
}

#[test]
fn selected_text_is_char_indexed() {
    let mut w = TextAreaWidget::default();
    w.set_text("héllo");
    w.set_selection(Some(Selection::new((0, 1), (0, 3))));
    assert_eq!(w.selected_text().as_deref(), Some("él"));
}

#[test]
fn delete_selection_without_selection_is_false() {
    let mut w = TextAreaWidget::default();
    w.set_text("abc");
    assert!(!w.delete_selection());
    w.start_selection();
    assert!(!w.delete_selection());
}

#[test]
fn delete_selection_removes_selected_text() {
    let mut w = TextAreaWidget::default();
    w.set_text("hello world");
    w.set_selection(Some(Selection::new((0, 5), (0, 11))));
    assert!(w.delete_selection());
    assert_eq!(w.text(), "hello");
    assert_eq!(w.selection(), None);
}

#[test]
fn delete_multiline_selection() {
    let mut w = TextAreaWidget::default();
    w.set_text("one\ntwo\nthree");
    w.set_selection(Some(Selection::new((0, 1), (2, 2))));
    assert!(w.delete_selection());
    assert_eq!(w.text(), "oree");
}

#[test]
fn copy_and_cut_without_selection_fail_with_message() {
    let mut w = TextAreaWidget::default();
    w.set_text("abc");
    let e = w.copy_selection().unwrap_err().to_string();
    assert!(e.contains("No selection"), "{e}");
    let e = w.cut_selection().unwrap_err().to_string();
    assert!(e.contains("No selection"), "{e}");
    assert_eq!(w.text(), "abc");
}

#[test]
fn cut_selection_deletes_only_when_copy_succeeded() {
    let mut w = TextAreaWidget::default();
    w.set_text("hello world");
    w.set_selection(Some(Selection::new((0, 0), (0, 5))));
    match w.cut_selection() {
        Ok(()) => assert_eq!(w.text(), " world"),
        Err(_) => {
            assert_eq!(w.text(), "hello world");
            assert!(w.selection().is_some());
        }
    }
}

#[test]
fn paste_failure_leaves_text_untouched() {
    let mut w = TextAreaWidget::default();
    w.set_text("keep");
    if w.paste_from_clipboard().is_err() {
        assert_eq!(w.text(), "keep");
    }
}

#[test]
fn draft_save_restore_cycle() {
    let mut w = TextAreaWidget::default();
    assert!(!w.has_draft());
    w.save_draft();
    assert!(!w.has_draft());
    w.set_text("draft text");
    w.save_draft();
    assert!(w.has_draft());
    assert_eq!(w.peek_draft(), Some("draft text"));
    w.clear();
    assert!(w.restore_draft());
    assert_eq!(w.text(), "draft text");
    assert!(!w.has_draft());
    assert!(!w.restore_draft());
    w.save_draft();
    w.clear_draft();
    assert_eq!(w.peek_draft(), None);
}

#[test]
fn render_draws_text_into_buffer() {
    let mut w = TextAreaWidget::default();
    w.set_text("hello\nworld");
    let area = Rect::new(0, 0, 10, 3);
    let mut buf = Buffer::empty(area);
    w.render(area, &mut buf);
    let row = |y: u16| -> String { (0..10).map(|x| buf[(x, y)].symbol().to_string()).collect() };
    assert!(row(0).starts_with("hello"), "{:?}", row(0));
    assert!(row(1).starts_with("world"), "{:?}", row(1));
    assert_eq!(w.widget().lines(), &["hello", "world"]);
}

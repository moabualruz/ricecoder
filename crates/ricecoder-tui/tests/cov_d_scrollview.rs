use ratatui::{backend::TestBackend, buffer::Buffer, layout::Rect, Terminal};
use ricecoder_tui::scrollview_widget::*;

fn row(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width)
        .map(|x| buf[(x, y)].symbol().to_string())
        .collect()
}

fn draw(w: &mut ScrollViewWidget, width: u16, height: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|f| {
        let area = Rect::new(0, 0, width, height);
        w.render(f, area);
    })
    .unwrap();
    term.backend().buffer().clone()
}

#[test]
fn scroll_state_basics() {
    let mut s = ScrollState::new(100, 10);
    assert_eq!(s.position(), 0);
    s.set_position(40);
    assert_eq!(s.position(), 40);
}

#[test]
fn scroll_state_resize_clamps_to_new_max() {
    let mut s = ScrollState::new(100, 10);
    s.set_position(90);
    s.handle_resize(50);
    assert_eq!(s.position(), 50);
    s.handle_resize(10);
    assert_eq!(s.position(), 50);
    s.handle_resize(100);
    assert_eq!(s.position(), 0);
}

#[test]
fn scroll_state_resize_with_empty_content() {
    let mut s = ScrollState::new(0, 5);
    s.set_position(3);
    s.handle_resize(2);
    assert_eq!(s.position(), 0);
}

#[test]
fn scroll_bar_info_equality() {
    let a = ScrollBarInfo {
        position: 1,
        total_content_height: 10,
        visible_height: 3,
    };
    assert_eq!(a, a);
}

#[test]
fn messages_add_clear_and_count() {
    let mut w = ScrollViewWidget::default();
    assert_eq!(w.message_count(), 0);
    w.add_message("a");
    w.add_message(String::from("b"));
    assert_eq!(w.message_count(), 2);
    assert_eq!(w.total_height(), 2);
    w.select(1);
    w.clear();
    assert_eq!(w.message_count(), 0);
    assert_eq!(w.selected(), None);
}

#[test]
fn selection_rules() {
    let mut w = ScrollViewWidget::new("T");
    w.select(0);
    assert_eq!(w.selected(), None);
    for m in ["a", "b", "c"] {
        w.add_message(m);
    }
    w.select(5);
    assert_eq!(w.selected(), None);
    w.select(1);
    assert_eq!(w.selected(), Some(1));
    assert_eq!(w.selected_message(), Some("b"));
    w.deselect();
    assert_eq!(w.selected_message(), None);
}

#[test]
fn next_and_prev_navigation() {
    let mut w = ScrollViewWidget::new("T");
    for m in ["a", "b"] {
        w.add_message(m);
    }
    w.select_prev();
    assert_eq!(w.selected(), None);
    w.select_next();
    assert_eq!(w.selected(), Some(0));
    w.select_next();
    assert_eq!(w.selected(), Some(1));
    w.select_next();
    assert_eq!(w.selected(), Some(1));
    w.select_prev();
    assert_eq!(w.selected(), Some(0));
    w.select_prev();
    assert_eq!(w.selected(), None);
}

#[test]
fn visible_messages_takes_first_height() {
    let mut w = ScrollViewWidget::new("T");
    for m in ["a", "b", "c"] {
        w.add_message(m);
    }
    assert_eq!(w.visible_messages(2), vec!["a", "b"]);
    assert_eq!(w.visible_messages(10), vec!["a", "b", "c"]);
}

#[test]
fn position_flags_are_stubbed() {
    let w = ScrollViewWidget::new("T");
    assert!(w.is_at_top());
    assert!(!w.is_at_bottom(5));
}

#[test]
fn scroll_helpers_do_not_panic() {
    let mut w = ScrollViewWidget::new("T");
    for i in 0..20 {
        w.add_message(format!("m{i}"));
    }
    w.scroll_to_bottom(5);
    w.scroll_to_bottom(50);
    w.set_auto_scroll(true, 5);
    w.set_auto_scroll(false, 5);
    w.set_title("X");
    w.set_show_borders(false);
}

#[test]
fn render_with_borders_shows_title_and_messages() {
    let mut w = ScrollViewWidget::new("Chat");
    w.add_message("hello");
    w.add_message("world");
    w.select(1);
    let buf = draw(&mut w, 20, 6);
    assert!(row(&buf, 0).starts_with("┌Chat"));
    assert!(row(&buf, 1).contains("  hello"));
    assert!(row(&buf, 2).contains("> world"));
    assert_eq!(buf[(0, 1)].symbol(), "│");
    assert!(row(&buf, 5).starts_with("└"));
}

#[test]
fn render_without_borders_uses_whole_area() {
    let mut w = ScrollViewWidget::new("Chat");
    w.set_show_borders(false);
    w.add_message("hi");
    let buf = draw(&mut w, 10, 3);
    assert!(row(&buf, 0).starts_with("  hi"));
    assert!(!row(&buf, 0).contains("Chat"));
}

#[test]
fn render_empty_widget_shows_only_frame() {
    let mut w = ScrollViewWidget::new("Empty");
    let buf = draw(&mut w, 12, 4);
    assert!(row(&buf, 0).contains("Empty"));
    assert_eq!(row(&buf, 1).trim_matches(|c| c == '│' || c == ' '), "");
}

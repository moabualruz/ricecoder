use ricecoder_tui::popup_widget::*;

#[test]
fn popup_type_names_and_colors() {
    let all = [
        (PopupType::Confirmation, "Confirmation", "\x1b[36m"),
        (PopupType::Information, "Information", "\x1b[32m"),
        (PopupType::Warning, "Warning", "\x1b[33m"),
        (PopupType::Error, "Error", "\x1b[31m"),
        (PopupType::Input, "Input", "\x1b[36m"),
    ];
    for (t, n, c) in all {
        assert_eq!(t.name(), n);
        assert_eq!(t.color_code(), c);
    }
}

#[test]
fn button_builder() {
    let b = PopupButton::new("Yes", "yes");
    assert_eq!(b.label, "Yes");
    assert_eq!(b.id, "yes");
    assert!(!b.is_default);
    assert!(b.with_default(true).is_default);
}

#[test]
fn constructors_set_type_and_buttons() {
    let c = PopupWidget::confirmation("T", "M");
    assert_eq!(c.popup_type(), PopupType::Confirmation);
    assert_eq!(c.buttons().len(), 2);
    assert_eq!(c.buttons()[0].id, "yes");
    assert_eq!(c.buttons()[1].id, "no");
    assert_eq!(c.title(), "T");
    assert_eq!(c.message(), "M");

    assert_eq!(
        PopupWidget::information("a", "b").popup_type(),
        PopupType::Information
    );
    assert_eq!(
        PopupWidget::warning("a", "b").popup_type(),
        PopupType::Warning
    );
    assert_eq!(PopupWidget::error("a", "b").popup_type(), PopupType::Error);
    let i = PopupWidget::input("a", "b");
    assert_eq!(i.popup_type(), PopupType::Input);
    assert_eq!(i.buttons().len(), 2);
    assert_eq!(i.buttons()[1].id, "cancel");
}

#[test]
fn default_is_empty_information() {
    let d = PopupWidget::default();
    assert_eq!(d.popup_type(), PopupType::Information);
    assert_eq!(d.title(), "Information");
    assert_eq!(d.message(), "");
    assert!(!d.is_visible());
}

#[test]
fn show_hide_and_default_button_selection() {
    let mut p = PopupWidget::confirmation("T", "M");
    assert!(!p.is_visible());
    p.select_next_button();
    assert_eq!(p.selected_button_id(), Some("no"));
    p.show();
    assert!(p.is_visible());
    assert_eq!(p.selected_button_id(), Some("yes"));
    p.hide();
    assert!(!p.is_visible());
}

#[test]
fn button_navigation_clamps() {
    let mut p = PopupWidget::confirmation("T", "M");
    p.select_prev_button();
    assert_eq!(p.selected_button_id(), Some("yes"));
    p.select_next_button();
    p.select_next_button();
    assert_eq!(p.selected_button_id(), Some("no"));
    assert_eq!(p.selected_button().unwrap().label, "No");
    p.select_prev_button();
    assert_eq!(p.selected_button_id(), Some("yes"));
}

#[test]
fn select_next_with_no_buttons_does_not_panic() {
    let mut p = PopupWidget::new(PopupType::Warning, "T", "M");
    p.select_next_button();
    p.select_prev_button();
    assert!(p.selected_button().is_none());
    assert!(p.selected_button_id().is_none());
}

#[test]
fn select_button_by_id() {
    let mut p = PopupWidget::input("T", "M");
    assert!(p.select_button_by_id("cancel"));
    assert_eq!(p.selected_button_id(), Some("cancel"));
    assert!(!p.select_button_by_id("nope"));
    assert_eq!(p.selected_button_id(), Some("cancel"));
}

#[test]
fn show_without_default_keeps_selection() {
    let mut p = PopupWidget::new(PopupType::Input, "T", "M");
    p.add_button(PopupButton::new("A", "a"));
    p.add_button(PopupButton::new("B", "b"));
    p.select_next_button();
    p.show();
    assert_eq!(p.selected_button_id(), Some("b"));
}

#[test]
fn message_and_input_text_editing() {
    let mut p = PopupWidget::input("T", "M");
    p.set_message("new");
    assert_eq!(p.message(), "new");
    assert_eq!(p.input_text(), "");
    p.append_input('a');
    p.append_input('é');
    assert_eq!(p.input_text(), "aé");
    p.backspace_input();
    assert_eq!(p.input_text(), "a");
    p.set_input_text("hello");
    assert_eq!(p.input_text(), "hello");
    p.clear_input();
    assert_eq!(p.input_text(), "");
    p.backspace_input();
    assert_eq!(p.input_text(), "");
}

#[test]
fn dimensions_follow_message_and_limits() {
    let mut p = PopupWidget::new(PopupType::Information, "T", "hello");
    assert_eq!(p.max_width(), 80);
    assert_eq!(p.max_height(), 24);
    assert_eq!(p.width(), 9);
    assert_eq!(p.height(), 3);
    p.add_button(PopupButton::new("OK", "ok"));
    assert_eq!(p.height(), 6);
    p.set_max_width(5);
    p.set_max_height(4);
    assert_eq!(p.width(), 5);
    assert_eq!(p.height(), 4);
    assert_eq!(p.max_width(), 5);
    assert_eq!(p.max_height(), 4);
}

#[test]
fn format_display_marks_selected_button() {
    let p = PopupWidget::confirmation("Quit", "Really?");
    let out = p.format_display();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "┌─ Quit ─┐");
    assert_eq!(lines[1], "│ Really? │");
    assert_eq!(lines[2], "├─────────────────┤");
    assert_eq!(lines[3], "│ [Yes]   No  │");
    assert_eq!(lines[4], "└─────────────────┘");
}

#[test]
fn format_display_without_buttons_omits_separator() {
    let p = PopupWidget::new(PopupType::Warning, "W", "careful");
    let out = p.format_display();
    assert!(!out.contains('├'));
    assert_eq!(out.lines().count(), 3);
}

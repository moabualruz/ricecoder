use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier};
use ratatui::widgets::StatefulWidget;
use ricecoder_tui::tui::prompt::autocomplete_widget::{
    render_autocomplete_hints, AutocompleteState, AutocompleteWidget, AutocompleteWidgetConfig,
    Suggestion, SuggestionCategory,
};

fn rows(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[Position::new(x, y)].symbol().to_string())
                .collect::<String>()
        })
        .collect()
}

fn col(row: &str, needle: &str) -> u16 {
    let b = row.find(needle).unwrap();
    row[..b].chars().count() as u16
}

fn render(state: &mut AutocompleteState, w: u16, h: u16) -> Buffer {
    let area = Rect::new(0, 0, w, h);
    let mut buf = Buffer::empty(area);
    AutocompleteWidget::new().render(area, &mut buf, state);
    buf
}

#[test]
fn categories_have_distinct_names_colors_icons() {
    use SuggestionCategory::*;
    let all = [File, Agent, Command, History, Snippet];
    let names: Vec<_> = all.iter().map(|c| c.name()).collect();
    assert_eq!(
        names,
        ["Files", "Agents", "Commands", "History", "Snippets"]
    );
    let colors: Vec<_> = all.iter().map(|c| c.color()).collect();
    assert_eq!(
        colors,
        [
            Color::Cyan,
            Color::Magenta,
            Color::Yellow,
            Color::Blue,
            Color::Green
        ]
    );
    let mut icons: Vec<_> = all.iter().map(|c| c.icon()).collect();
    icons.sort();
    icons.dedup();
    assert_eq!(icons.len(), 5);
}

#[test]
fn suggestion_builders() {
    let s = Suggestion::new("main.rs", SuggestionCategory::File)
        .with_value("src/main.rs")
        .with_matches(vec![0, 2])
        .with_score(7);
    assert_eq!(s.text, "main.rs");
    assert_eq!(s.value, "src/main.rs");
    assert_eq!(s.match_indices, vec![0, 2]);
    assert_eq!(s.score, 7);
    assert!(s.description.is_none());
    let d = Suggestion::new("x", SuggestionCategory::Agent);
    assert_eq!(d.value, "x");
}

#[test]
fn state_navigation_on_empty_is_noop() {
    let mut st = AutocompleteState::new();
    st.select_next();
    st.select_prev();
    assert_eq!(st.selected, 0);
    assert!(st.selected_suggestion().is_none());
}

#[test]
fn state_show_resets_selection_and_hide_clears() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![
            Suggestion::new("a", SuggestionCategory::File),
            Suggestion::new("b", SuggestionCategory::File),
        ],
        Position::new(3, 4),
    );
    st.select_next();
    assert_eq!(st.selected_suggestion().unwrap().text, "b");
    st.show(
        vec![Suggestion::new("z", SuggestionCategory::File)],
        Position::new(1, 2),
    );
    assert_eq!(st.selected, 0);
    assert_eq!(st.anchor, Position::new(1, 2));
    st.set_input("zz");
    assert_eq!(st.input, "zz");
    st.hide();
    assert!(!st.visible);
    assert!(st.suggestions.is_empty());
}

#[test]
fn hidden_or_empty_state_renders_nothing() {
    let mut st = AutocompleteState::new();
    let buf = render(&mut st, 30, 8);
    assert!(rows(&buf).iter().all(|r| r.trim().is_empty()));
    st.visible = true;
    let buf = render(&mut st, 30, 8);
    assert!(rows(&buf).iter().all(|r| r.trim().is_empty()));
}

#[test]
fn popup_renders_below_anchor_with_border_and_items() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![
            Suggestion::new("alpha.rs", SuggestionCategory::File).with_description("first"),
            Suggestion::new("beta.rs", SuggestionCategory::Command),
        ],
        Position::new(2, 1),
    );
    let buf = render(&mut st, 40, 12);
    let r = rows(&buf);
    assert!(r[2].contains('┌'));
    assert!(r[3].contains("alpha.rs first"));
    assert!(r[4].contains("beta.rs"));
    assert!(r[5].contains('└'));
    assert_eq!(buf[Position::new(2, 2)].symbol(), "┌");
    assert_eq!(buf[Position::new(2, 2)].fg, Color::Rgb(88, 91, 112));
}

#[test]
fn selected_row_gets_selected_background() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![
            Suggestion::new("one", SuggestionCategory::File),
            Suggestion::new("two", SuggestionCategory::File),
        ],
        Position::new(0, 0),
    );
    st.select_next();
    let buf = render(&mut st, 30, 10);
    let row_one = (0..10)
        .find(|&y| rows(&buf)[y as usize].contains("one"))
        .unwrap();
    let row_two = (0..10)
        .find(|&y| rows(&buf)[y as usize].contains("two"))
        .unwrap();
    assert_ne!(buf[Position::new(10, row_one)].bg, Color::Rgb(49, 50, 68));
    assert_eq!(buf[Position::new(10, row_two)].bg, Color::Rgb(49, 50, 68));
}

#[test]
fn match_indices_are_highlighted_bold() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![Suggestion::new("hello", SuggestionCategory::Snippet).with_matches(vec![1, 3])],
        Position::new(0, 0),
    );
    let buf = render(&mut st, 30, 10);
    let y = (0..10)
        .find(|&y| rows(&buf)[y as usize].contains("hello"))
        .unwrap();
    let x0 = col(&rows(&buf)[y as usize], "hello");
    let at = |dx: u16| &buf[Position::new(x0 + dx, y)];
    assert_eq!(at(1).symbol(), "e");
    assert_eq!(at(1).fg, Color::Yellow);
    assert!(at(1).modifier.contains(Modifier::BOLD));
    assert_eq!(at(3).symbol(), "l");
    assert_eq!(at(3).fg, Color::Yellow);
    assert_eq!(at(0).fg, Color::White);
    assert_eq!(at(2).fg, Color::White);
    assert_eq!(at(4).fg, Color::White);
}

#[test]
fn out_of_range_match_indices_are_ignored() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![Suggestion::new("abc", SuggestionCategory::File).with_matches(vec![9])],
        Position::new(0, 0),
    );
    let buf = render(&mut st, 30, 10);
    assert!(rows(&buf).iter().any(|r| r.contains("abc")));
}

#[test]
fn popup_flips_above_anchor_near_bottom() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![
            Suggestion::new("a1", SuggestionCategory::File),
            Suggestion::new("a2", SuggestionCategory::File),
        ],
        Position::new(0, 9),
    );
    let buf = render(&mut st, 30, 10);
    let r = rows(&buf);
    assert!(r[5].contains('┌'));
    assert!(r[6].contains("a1"));
    assert!(r[7].contains("a2"));
    assert!(r[8].contains('└'));
}

#[test]
fn popup_x_is_clamped_inside_area() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![Suggestion::new("edge", SuggestionCategory::File)],
        Position::new(38, 0),
    );
    let cfg = AutocompleteWidgetConfig {
        max_width: 20,
        ..AutocompleteWidgetConfig::default()
    };
    let area = Rect::new(0, 0, 40, 10);
    let mut buf = Buffer::empty(area);
    AutocompleteWidget::with_config(cfg).render(area, &mut buf, &mut st);
    let r = rows(&buf);
    assert_eq!(r[1].find('┌'), Some(20));
    assert!(r[2].contains("edge"));
}

#[test]
fn custom_config_colors_apply() {
    let mut st = AutocompleteState::new();
    st.show(
        vec![Suggestion::new("zed", SuggestionCategory::File).with_description("desc")],
        Position::new(0, 0),
    );
    let cfg = AutocompleteWidgetConfig {
        text_color: Color::Red,
        text_muted: Color::Blue,
        border_color: Color::Green,
        ..AutocompleteWidgetConfig::default()
    };
    let area = Rect::new(0, 0, 30, 8);
    let mut buf = Buffer::empty(area);
    AutocompleteWidget::with_config(cfg).render(area, &mut buf, &mut st);
    let r = rows(&buf);
    let y = r.iter().position(|l| l.contains("zed")).unwrap();
    let x = col(&r[y], "zed");
    assert_eq!(buf[Position::new(x, y as u16)].fg, Color::Red);
    let dx = col(&r[y], "desc");
    assert_eq!(buf[Position::new(dx, y as u16)].fg, Color::Blue);
    assert_eq!(buf[Position::new(0, 1)].fg, Color::Green);
}

#[test]
fn hints_render_only_when_visible() {
    let area = Rect::new(0, 0, 40, 1);
    let mut buf = Buffer::empty(area);
    render_autocomplete_hints(area, &mut buf, false);
    assert!(rows(&buf)[0].trim().is_empty());
    render_autocomplete_hints(area, &mut buf, true);
    assert!(rows(&buf)[0].starts_with("↑↓ navigate  Tab select  Esc close"));
    assert_eq!(buf[Position::new(0, 0)].fg, Color::White);
    assert_eq!(buf[Position::new(3, 0)].fg, Color::Gray);
}

#[test]
fn default_config_values() {
    let c = AutocompleteWidgetConfig::default();
    assert_eq!(c.max_height, 10);
    assert_eq!(c.max_width, 60);
    assert_eq!(c.match_color, Color::Yellow);
    let _ = AutocompleteWidget::default();
}

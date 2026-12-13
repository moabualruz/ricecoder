use ratatui::{
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    widgets::Widget,
};
use ricecoder_tui::code_editor_widget::{CodeEditorWidget, CodeLine, Language, SyntaxTheme};

fn rows(buf: &Buffer, area: Rect) -> Vec<String> {
    (area.y..area.y + area.height)
        .map(|y| {
            (area.x..area.x + area.width)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect()
        })
        .collect()
}

fn key(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

#[test]
fn extension_detection() {
    let cases = [
        ("rs", Language::Rust),
        ("PY", Language::Python),
        ("js", Language::JavaScript),
        ("ts", Language::TypeScript),
        ("go", Language::Go),
        ("java", Language::Java),
        ("c", Language::C),
        ("hpp", Language::C),
        ("cxx", Language::C),
        ("sh", Language::Shell),
        ("bash", Language::Shell),
        ("yml", Language::Yaml),
        ("yaml", Language::Yaml),
        ("json", Language::Json),
        ("md", Language::Markdown),
        ("markdown", Language::Markdown),
        ("sql", Language::Sql),
        ("htm", Language::Html),
        ("css", Language::Css),
        ("zzz", Language::PlainText),
    ];
    for (ext, lang) in cases {
        assert_eq!(Language::from_extension(ext), lang, "{ext}");
    }
}

#[test]
fn language_names() {
    let cases = [
        (Language::Rust, "Rust"),
        (Language::Python, "Python"),
        (Language::JavaScript, "JavaScript"),
        (Language::TypeScript, "TypeScript"),
        (Language::Go, "Go"),
        (Language::Java, "Java"),
        (Language::Kotlin, "Kotlin"),
        (Language::C, "C/C++"),
        (Language::Shell, "Shell"),
        (Language::Yaml, "YAML"),
        (Language::Json, "JSON"),
        (Language::Markdown, "Markdown"),
        (Language::Sql, "SQL"),
        (Language::Html, "HTML"),
        (Language::Css, "CSS"),
        (Language::Php, "PHP"),
        (Language::Ruby, "Ruby"),
        (Language::Swift, "Swift"),
        (Language::Scala, "Scala"),
        (Language::Cpp, "C++"),
        (Language::Unknown, "Unknown"),
        (Language::PlainText, "Plain Text"),
    ];
    for (lang, name) in cases {
        assert_eq!(lang.name(), name);
    }
}

#[test]
fn code_line_defaults() {
    let l = CodeLine::new(3, "let x = 1;", Language::Rust);
    assert_eq!(l.line_number, 3);
    assert_eq!(l.content, "let x = 1;");
    assert_eq!(l.language, Language::Rust);
    assert!(!l.highlighted);
    assert_ne!(SyntaxTheme::Dark, SyntaxTheme::Light);
}

#[test]
fn title_and_borders() {
    let mut w = CodeEditorWidget::default();
    assert_eq!(w.title(), "Code");
    w.set_title("main.rs");
    assert_eq!(w.title(), "main.rs");
}

#[test]
fn render_with_border_and_content() {
    let mut w = CodeEditorWidget::new(Language::Rust);
    w.set_title("T");
    w.set_content("hello\nworld");
    let area = Rect::new(0, 0, 12, 6);
    let mut buf = Buffer::empty(area);
    (&mut w).render(area, &mut buf);
    let r = rows(&buf, area);
    assert!(r[0].starts_with("┌T"), "{:?}", r[0]);
    assert!(r[1].contains("hello"), "{:?}", r[1]);
    assert!(r[2].contains("world"), "{:?}", r[2]);
    assert!(r[4].contains("Normal"), "{:?}", r[4]);
    assert!(r[5].starts_with('└'));
}

#[test]
fn render_without_border_uses_full_area() {
    let mut w = CodeEditorWidget::default();
    w.set_show_borders(false);
    w.set_content("abc");
    let area = Rect::new(0, 0, 8, 4);
    let mut buf = Buffer::empty(area);
    (&mut w).render(area, &mut buf);
    let r = rows(&buf, area);
    assert!(r[0].starts_with("Code"), "{:?}", r[0]);
    assert!(r[1].starts_with("abc"), "{:?}", r[1]);
    assert!(!rows(&buf, area).iter().any(|l| l.contains('┌')));
}

#[test]
fn vim_keys_edit_content() {
    let mut w = CodeEditorWidget::default();
    w.set_content("ab");
    w.handle_key_event(key('i'));
    w.handle_key_event(key('X'));
    w.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    let area = Rect::new(0, 0, 10, 6);
    let mut buf = Buffer::empty(area);
    (&mut w).render(area, &mut buf);
    assert!(
        rows(&buf, area).iter().any(|l| l.contains("Xab")),
        "{:?}",
        rows(&buf, area)
    );
}

#[test]
fn editor_state_accessors_agree() {
    let mut w = CodeEditorWidget::default();
    w.set_content("one\ntwo");
    assert_eq!(w.editor_state().lines.len(), 2);
    w.editor_state_mut().cursor.row = 1;
    assert_eq!(w.editor_state().cursor.row, 1);
}

#[test]
fn get_content_returns_what_was_set() {
    let mut w = CodeEditorWidget::default();
    w.set_content("one\ntwo");
    assert_eq!(w.get_content(), "one\ntwo");
}

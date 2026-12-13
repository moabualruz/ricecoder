use ricecoder_tui::input::*;

#[test]
fn detect_intent_keywords() {
    let cases = [
        ("Generate a function", Intent::Generate),
        ("please CREATE a file", Intent::Generate),
        ("write something", Intent::Generate),
        ("explain this", Intent::Explain),
        ("what is a monad", Intent::Explain),
        ("how does it work", Intent::Explain),
        ("fix this", Intent::Fix),
        ("there is a bug", Intent::Fix),
        ("got an error", Intent::Fix),
        ("refactor it", Intent::Refactor),
        ("improve speed", Intent::Refactor),
        ("optimize loops", Intent::Refactor),
        ("add a test", Intent::Test),
        ("add a comment", Intent::Document),
        ("document api", Intent::Document),
        ("execute it", Intent::Execute),
        ("run it", Intent::Execute),
        ("a command", Intent::Execute),
        ("help me", Intent::Help),
        ("anyone there?", Intent::Help),
        ("hello", Intent::Chat),
        ("", Intent::Chat),
    ];
    for (input, expected) in cases {
        assert_eq!(InputAnalyzer::detect_intent(input), expected, "{input}");
    }
}

#[test]
fn intent_priority_generate_over_fix() {
    assert_eq!(
        InputAnalyzer::detect_intent("create a fix"),
        Intent::Generate
    );
}

#[test]
fn suggestions_per_intent() {
    let cases = [
        (Intent::Generate, vec!["generate", "create", "scaffold"]),
        (Intent::Explain, vec!["explain", "describe", "clarify"]),
        (Intent::Fix, vec!["fix", "debug", "resolve"]),
        (Intent::Refactor, vec!["refactor", "improve", "optimize"]),
        (Intent::Test, vec!["test", "unit-test", "validate"]),
        (Intent::Document, vec!["document", "comment", "annotate"]),
        (Intent::Execute, vec!["execute", "run", "apply"]),
        (Intent::Help, vec!["help", "guide", "tutorial"]),
        (Intent::Chat, vec!["chat", "discuss", "ask"]),
    ];
    for (i, s) in cases {
        assert_eq!(InputAnalyzer::suggest_commands(i), s);
    }
}

#[test]
fn validate_input_rules() {
    assert!(InputAnalyzer::validate_input("ok").is_ok());
    assert_eq!(
        InputAnalyzer::validate_input("   \n"),
        Err("Input cannot be empty".to_string())
    );
    assert!(InputAnalyzer::validate_input(&"a".repeat(10000)).is_ok());
    assert_eq!(
        InputAnalyzer::validate_input(&"a".repeat(10001)),
        Err("Input is too long (max 10000 characters)".to_string())
    );
}

fn typed(s: &str) -> ChatInputWidget {
    let mut w = ChatInputWidget::new();
    for c in s.chars() {
        w.insert_char(c);
    }
    w
}

#[test]
fn widget_starts_empty() {
    let w = ChatInputWidget::default();
    assert_eq!(w.text, "");
    assert_eq!(w.cursor, 0);
    assert_eq!(w.intent, Intent::Chat);
    assert!(w.history.is_empty());
    assert_eq!(w.history_index, None);
}

#[test]
fn typing_updates_text_cursor_and_intent() {
    let w = typed("fix it");
    assert_eq!(w.text, "fix it");
    assert_eq!(w.cursor, 6);
    assert_eq!(w.intent, Intent::Fix);
    assert_eq!(w.suggestions(), vec!["fix", "debug", "resolve"]);
}

#[test]
fn editing_in_the_middle() {
    let mut w = typed("abc");
    w.move_left();
    w.insert_char('X');
    assert_eq!(w.text, "abXc");
    assert_eq!(w.cursor, 3);
    w.backspace();
    assert_eq!(w.text, "abc");
    w.delete();
    assert_eq!(w.text, "ab");
    w.delete();
    assert_eq!(w.text, "ab");
}

#[test]
fn backspace_at_start_is_noop() {
    let mut w = typed("a");
    w.move_start();
    w.backspace();
    assert_eq!(w.text, "a");
    assert_eq!(w.cursor, 0);
}

#[test]
fn cursor_movement_bounds() {
    let mut w = typed("ab");
    w.move_right();
    assert_eq!(w.cursor, 2);
    w.move_start();
    w.move_left();
    assert_eq!(w.cursor, 0);
    w.move_right();
    assert_eq!(w.cursor, 1);
    w.move_end();
    assert_eq!(w.cursor, 2);
}

#[test]
fn multibyte_chars_do_not_corrupt_cursor() {
    let mut w = typed("aé");
    w.insert_char('b');
    assert_eq!(w.text, "aéb");
    w.backspace();
    w.backspace();
    assert_eq!(w.text, "a");
    w.insert_char('日');
    w.move_left();
    w.delete();
    assert_eq!(w.text, "a");
}

#[test]
fn submit_records_history_and_resets() {
    let mut w = typed("run it");
    let out = w.submit();
    assert_eq!(out, "run it");
    assert_eq!(w.text, "");
    assert_eq!(w.cursor, 0);
    assert_eq!(w.intent, Intent::Chat);
    assert_eq!(w.history, vec!["run it"]);
}

#[test]
fn history_navigation() {
    let mut w = ChatInputWidget::new();
    w.history_up();
    w.history_down();
    assert_eq!(w.text, "");
    for s in ["one", "two", "three"] {
        for c in s.chars() {
            w.insert_char(c);
        }
        w.submit();
    }
    w.history_up();
    assert_eq!(w.text, "three");
    assert_eq!(w.cursor, 5);
    w.history_up();
    assert_eq!(w.text, "two");
    w.history_up();
    assert_eq!(w.text, "one");
    w.history_up();
    assert_eq!(w.text, "one");
    w.history_down();
    assert_eq!(w.text, "two");
    w.history_down();
    assert_eq!(w.text, "three");
    w.history_down();
    assert_eq!(w.text, "");
    assert_eq!(w.history_index, None);
    w.history_down();
    assert_eq!(w.text, "");
}

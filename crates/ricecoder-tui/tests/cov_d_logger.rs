use ricecoder_tui::logger_widget::*;

fn msgs(w: &LoggerWidget) -> Vec<String> {
    w.filtered_logs()
        .iter()
        .map(|e| e.message.clone())
        .collect()
}

#[test]
fn level_strings_colors_and_order() {
    let all = [
        (LogLevel::Trace, "TRACE", "\x1b[90m"),
        (LogLevel::Debug, "DEBUG", "\x1b[36m"),
        (LogLevel::Info, "INFO", "\x1b[32m"),
        (LogLevel::Warn, "WARN", "\x1b[33m"),
        (LogLevel::Error, "ERROR", "\x1b[31m"),
    ];
    for (l, s, c) in all {
        assert_eq!(l.as_str(), s);
        assert_eq!(l.color_code(), c);
    }
    assert!(LogLevel::Trace < LogLevel::Debug);
    assert!(LogLevel::Warn < LogLevel::Error);
}

#[test]
fn entry_format_defaults_and_module() {
    let e = LogEntry::new(LogLevel::Info, "hello");
    assert!(e.module.is_none());
    assert_eq!(e.timestamp.len(), 8);
    assert_eq!(e.format(), format!("[{}] INFO app - hello", e.timestamp));
    let e = e.with_module("net");
    assert_eq!(e.format(), format!("[{}] INFO net - hello", e.timestamp));
}

#[test]
fn defaults() {
    let w = LoggerWidget::default();
    assert_eq!(w.log_count(), 0);
    assert_eq!(w.title(), "Logs");
    assert!(w.show_borders());
    assert_eq!(w.min_level(), LogLevel::Debug);
    assert_eq!(w.search_filter(), None);
    assert_eq!(w.scroll_offset(), 0);
    assert!(w.is_at_top());
}

#[test]
fn level_helpers_record_levels() {
    let mut w = LoggerWidget::new(10);
    w.debug("d");
    w.info("i");
    w.warn("w");
    w.error("e");
    let levels: Vec<LogLevel> = w.logs().iter().map(|e| e.level).collect();
    assert_eq!(
        levels,
        vec![
            LogLevel::Debug,
            LogLevel::Info,
            LogLevel::Warn,
            LogLevel::Error
        ]
    );
}

#[test]
fn max_logs_evicts_oldest() {
    let mut w = LoggerWidget::new(3);
    for i in 0..5 {
        w.info(format!("m{i}"));
    }
    assert_eq!(w.log_count(), 3);
    assert_eq!(msgs(&w), vec!["m2", "m3", "m4"]);
}

#[test]
fn min_level_filters_entries() {
    let mut w = LoggerWidget::new(10);
    w.log(LogEntry::new(LogLevel::Trace, "t"));
    w.debug("d");
    w.warn("w");
    assert_eq!(msgs(&w), vec!["d", "w"]);
    w.set_min_level(LogLevel::Trace);
    assert_eq!(msgs(&w), vec!["t", "d", "w"]);
    w.set_min_level(LogLevel::Warn);
    assert_eq!(msgs(&w), vec!["w"]);
}

#[test]
fn search_filter_is_case_insensitive() {
    let mut w = LoggerWidget::new(10);
    w.info("Connection OPENED");
    w.info("disk full");
    w.set_search_filter(Some("opened".into()));
    assert_eq!(msgs(&w), vec!["Connection OPENED"]);
    assert_eq!(w.search_filter(), Some("opened"));
    w.set_search_filter(None);
    assert_eq!(w.filtered_logs().len(), 2);
}

#[test]
fn auto_scroll_follows_tail() {
    let mut w = LoggerWidget::new(100);
    for i in 0..25 {
        w.info(format!("m{i}"));
    }
    assert_eq!(w.scroll_offset(), 15);
    assert!(w.is_at_bottom(10));
    let visible = w.visible_logs(10);
    assert_eq!(visible.len(), 10);
    assert_eq!(visible[0].message, "m15");
    assert_eq!(visible[9].message, "m24");
}

#[test]
fn manual_scrolling_is_bounded() {
    let mut w = LoggerWidget::new(100);
    w.set_auto_scroll(false);
    for i in 0..12 {
        w.info(format!("m{i}"));
    }
    assert_eq!(w.scroll_offset(), 0);
    w.scroll_up();
    assert_eq!(w.scroll_offset(), 0);
    w.scroll_down(10);
    w.scroll_down(10);
    w.scroll_down(10);
    assert_eq!(w.scroll_offset(), 2);
    assert!(w.is_at_bottom(10));
    assert!(!w.is_at_top());
    w.scroll_up();
    assert_eq!(w.scroll_offset(), 1);
    w.scroll_to_top();
    assert!(w.is_at_top());
    w.scroll_to_bottom(10);
    assert_eq!(w.scroll_offset(), 2);
}

#[test]
fn scroll_percentage_cases() {
    let mut w = LoggerWidget::new(100);
    assert_eq!(w.scroll_percentage(10), 100);
    w.set_auto_scroll(false);
    for i in 0..5 {
        w.info(format!("m{i}"));
    }
    assert_eq!(w.scroll_percentage(10), 100);
    for i in 5..30 {
        w.info(format!("m{i}"));
    }
    assert_eq!(w.scroll_percentage(10), 0);
    w.scroll_to_bottom(10);
    assert_eq!(w.scroll_percentage(10), 100);
    w.scroll_to_top();
    for _ in 0..10 {
        w.scroll_down(10);
    }
    assert_eq!(w.scroll_percentage(10), 50);
}

#[test]
fn clear_resets_logs_and_scroll() {
    let mut w = LoggerWidget::new(100);
    for i in 0..30 {
        w.info(format!("m{i}"));
    }
    assert!(w.scroll_offset() > 0);
    w.clear();
    assert_eq!(w.log_count(), 0);
    assert_eq!(w.scroll_offset(), 0);
}

#[test]
fn title_and_borders_setters() {
    let mut w = LoggerWidget::new(5);
    w.set_title("Debug");
    w.set_show_borders(false);
    assert_eq!(w.title(), "Debug");
    assert!(!w.show_borders());
}

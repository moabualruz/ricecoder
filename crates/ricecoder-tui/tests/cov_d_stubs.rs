use ricecoder_tui::error_handling::{ErrorCategory, ErrorManager, ErrorSeverity, RiceError};
use ricecoder_tui::menu_stub::{MenuItem, MenuWidget};
use ricecoder_tui::model::{ProviderConnectionState, ProviderInfo};

fn items(n: usize) -> Vec<MenuItem> {
    (0..n)
        .map(|i| MenuItem::new(format!("L{i}"), format!("v{i}")))
        .collect()
}

#[test]
fn menu_item_builder() {
    let i = MenuItem::new("Label", "value");
    assert_eq!(i.label, "Label");
    assert_eq!(i.value, "value");
    assert!(i.description.is_none());
    let i = i.with_description("desc");
    assert_eq!(i.description.as_deref(), Some("desc"));
}

#[test]
fn menu_widget_constructors() {
    let m = MenuWidget::new(items(2));
    assert!(m.title.is_none());
    assert_eq!(m.items.len(), 2);
    assert!(!m.is_open);
    let m = MenuWidget::with_title("Pick");
    assert_eq!(m.title.as_deref(), Some("Pick"));
    assert!(m.items.is_empty());
    assert!(m.selected().is_none());
}

#[test]
fn menu_open_close_add_clear() {
    let mut m = MenuWidget::with_title("t");
    m.open();
    assert!(m.is_open);
    m.close();
    assert!(!m.is_open);
    m.add_item(MenuItem::new("a", "1"));
    m.add_item(MenuItem::new("b", "2"));
    m.select_next();
    assert_eq!(m.selected_index(), 1);
    m.clear();
    assert!(m.items.is_empty());
    assert_eq!(m.selected_index(), 0);
}

#[test]
fn menu_selection_wraps_both_ways() {
    let mut m = MenuWidget::new(items(3));
    assert_eq!(m.selected().unwrap().value, "v0");
    m.select_prev();
    assert_eq!(m.selected().unwrap().value, "v2");
    m.select_next();
    assert_eq!(m.selected().unwrap().value, "v0");
    m.select_next();
    assert_eq!(m.selected().unwrap().value, "v1");
    m.select_prev();
    assert_eq!(m.selected().unwrap().value, "v0");
}

#[test]
fn menu_navigation_on_empty_is_noop() {
    let mut m = MenuWidget::new(vec![]);
    m.select_next();
    m.select_prev();
    assert_eq!(m.selected_index(), 0);
}

#[test]
fn provider_info_holds_state() {
    let p = ProviderInfo {
        id: "p".into(),
        name: "P".into(),
        state: ProviderConnectionState::Error,
        models: vec!["m".into()],
        error_message: Some("bad".into()),
        last_checked: None,
    };
    assert_eq!(p.state, ProviderConnectionState::Error);
    assert_ne!(p.state, ProviderConnectionState::Connected);
    assert_ne!(
        ProviderConnectionState::Disabled,
        ProviderConnectionState::Disconnected
    );
    assert_eq!(p.clone().error_message.as_deref(), Some("bad"));
}

#[test]
fn rice_error_display_and_defaults() {
    let e = RiceError::new("boom", ErrorCategory::Storage);
    assert_eq!(e.to_string(), "boom");
    assert_eq!(e.category, ErrorCategory::Storage);
    assert_eq!(e.severity, ErrorSeverity::Medium);
    let boxed: Box<dyn std::error::Error> = Box::new(e);
    assert_eq!(boxed.to_string(), "boom");
}

#[test]
fn severity_is_ordered() {
    assert!(ErrorSeverity::Low < ErrorSeverity::Medium);
    assert!(ErrorSeverity::High < ErrorSeverity::Critical);
}

#[test]
fn error_manager_handles_without_panic() {
    let m = ErrorManager::default();
    m.handle_error(RiceError::new("x", ErrorCategory::Internal));
    let _ = ErrorManager::new().clone();
}

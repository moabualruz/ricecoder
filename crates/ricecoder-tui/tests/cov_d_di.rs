#![allow(deprecated)]

use std::sync::Arc;

use ricecoder_di::DIContainer;
use ricecoder_tui::di::*;
use ricecoder_tui::lifecycle::TuiLifecycleManager;

#[test]
fn get_service_returns_none_for_unregistered_type() {
    let c = DIContainer::new();
    assert!(get_service::<TuiLifecycleManager>(&c).is_none());
    assert!(get_lifecycle_manager(&c).is_none());
}

#[test]
fn get_service_resolves_registered_instance() {
    let c = DIContainer::new();
    c.register(|_| Ok(Arc::new(TuiLifecycleManager::new())))
        .unwrap();
    let a = get_lifecycle_manager(&c).expect("registered");
    let b = get_service::<TuiLifecycleManager>(&c).expect("registered");
    assert!(Arc::ptr_eq(&a, &b));
}

#[test]
fn legacy_global_container_lifecycle() {
    assert!(!is_di_initialized());
    assert!(get_di_container().is_none());
    assert!(get_service_global::<TuiLifecycleManager>().is_none());

    initialize_di_container().expect("first init succeeds");
    assert!(is_di_initialized());
    assert!(get_di_container().is_some());

    let err = initialize_di_container().unwrap_err();
    assert!(err.to_string().contains("DIContainer"));
    let err = initialize_di_container_with_features(&["x"]).unwrap_err();
    assert!(err.to_string().contains("DIContainer"));
}

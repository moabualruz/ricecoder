use std::sync::{Arc, Mutex};

use ricecoder_tui::lifecycle::{
    get_lifecycle_manager_from_container, register_component_with_container,
};
use ricecoder_tui::{TuiLifecycleComponent, TuiLifecycleManager, TuiLifecycleState};

type Log = Arc<Mutex<Vec<String>>>;

#[derive(Debug)]
struct Probe {
    name: &'static str,
    log: Log,
    fail_init: bool,
    fail_start: bool,
    fail_stop: bool,
    fail_health: bool,
}

impl Probe {
    fn new(name: &'static str, log: &Log) -> Self {
        Self {
            name,
            log: log.clone(),
            fail_init: false,
            fail_start: false,
            fail_stop: false,
            fail_health: false,
        }
    }
}

#[async_trait::async_trait]
impl TuiLifecycleComponent for Probe {
    fn name(&self) -> &'static str {
        self.name
    }
    async fn initialize(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.log.lock().unwrap().push(format!("init:{}", self.name));
        if self.fail_init {
            Err("init boom".into())
        } else {
            Ok(())
        }
    }
    async fn start(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.log
            .lock()
            .unwrap()
            .push(format!("start:{}", self.name));
        if self.fail_start {
            Err("start boom".into())
        } else {
            Ok(())
        }
    }
    async fn stop(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.log.lock().unwrap().push(format!("stop:{}", self.name));
        if self.fail_stop {
            Err("stop boom".into())
        } else {
            Ok(())
        }
    }
    async fn health_check(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if self.fail_health {
            Err("unhealthy".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Debug)]
struct Minimal;

#[async_trait::async_trait]
impl TuiLifecycleComponent for Minimal {
    fn name(&self) -> &'static str {
        "minimal"
    }
    async fn initialize(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }
}

fn log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

#[test]
fn new_manager_is_empty() {
    let m = TuiLifecycleManager::default();
    assert!(m.get_all_component_states().is_empty());
    assert_eq!(m.get_component_state("x"), None);
    assert!(m.validate_memory_safety().is_ok());
}

#[test]
fn registered_component_starts_uninitialized() {
    let m = TuiLifecycleManager::new();
    m.register_component(Probe::new("a", &log()), vec![])
        .unwrap();
    assert_eq!(
        m.get_component_state("a"),
        Some(TuiLifecycleState::Uninitialized)
    );
    assert_eq!(
        m.get_all_component_states(),
        vec![("a".to_string(), TuiLifecycleState::Uninitialized)]
    );
}

#[test]
fn validate_rejects_duplicate_names() {
    let m = TuiLifecycleManager::new();
    let l = log();
    m.register_component(Probe::new("dup", &l), vec![]).unwrap();
    m.register_component(Probe::new("dup", &l), vec![]).unwrap();
    let err = m.validate_memory_safety().unwrap_err().to_string();
    assert!(err.contains("Duplicate component name: dup"), "{err}");
}

#[test]
fn validate_rejects_missing_dependency() {
    let m = TuiLifecycleManager::new();
    m.register_component(Probe::new("a", &log()), vec!["ghost".into()])
        .unwrap();
    let err = m.validate_memory_safety().unwrap_err().to_string();
    assert!(err.contains("'a'") && err.contains("'ghost'"), "{err}");
}

#[test]
fn validate_accepts_satisfied_dependency() {
    let m = TuiLifecycleManager::new();
    let l = log();
    m.register_component(Probe::new("base", &l), vec![])
        .unwrap();
    m.register_component(Probe::new("top", &l), vec!["base".into()])
        .unwrap();
    assert!(m.validate_memory_safety().is_ok());
}

#[tokio::test]
async fn initialize_orders_by_dependency_count_and_marks_ready() {
    let m = TuiLifecycleManager::new();
    let l = log();
    m.register_component(Probe::new("top", &l), vec!["base".into()])
        .unwrap();
    m.register_component(Probe::new("base", &l), vec![])
        .unwrap();
    m.initialize_all().await.unwrap();
    assert_eq!(*l.lock().unwrap(), vec!["init:base", "init:top"]);
    assert_eq!(
        m.get_component_state("base"),
        Some(TuiLifecycleState::Ready)
    );
    assert_eq!(m.get_component_state("top"), Some(TuiLifecycleState::Ready));
}

#[tokio::test]
async fn initialize_failure_sets_error_state_and_stops() {
    let m = TuiLifecycleManager::new();
    let l = log();
    let mut bad = Probe::new("bad", &l);
    bad.fail_init = true;
    m.register_component(bad, vec![]).unwrap();
    m.register_component(Probe::new("after", &l), vec!["bad".into()])
        .unwrap();
    let err = m.initialize_all().await.unwrap_err();
    assert_eq!(err.to_string(), "init boom");
    assert_eq!(m.get_component_state("bad"), Some(TuiLifecycleState::Error));
    assert_eq!(
        m.get_component_state("after"),
        Some(TuiLifecycleState::Uninitialized)
    );
    assert_eq!(*l.lock().unwrap(), vec!["init:bad"]);
}

#[tokio::test]
async fn start_all_only_starts_ready_components() {
    let m = TuiLifecycleManager::new();
    let l = log();
    m.register_component(Probe::new("a", &l), vec![]).unwrap();
    m.start_all().await.unwrap();
    assert!(l.lock().unwrap().is_empty());
    m.initialize_all().await.unwrap();
    m.start_all().await.unwrap();
    assert_eq!(*l.lock().unwrap(), vec!["init:a", "start:a"]);
}

#[tokio::test]
async fn start_failure_is_propagated() {
    let m = TuiLifecycleManager::new();
    let l = log();
    let mut p = Probe::new("a", &l);
    p.fail_start = true;
    m.register_component(p, vec![]).unwrap();
    m.initialize_all().await.unwrap();
    let err = m.start_all().await.unwrap_err();
    assert_eq!(err.to_string(), "start boom");
}

#[tokio::test]
async fn default_trait_methods_succeed() {
    let m = TuiLifecycleManager::new();
    m.register_component(Minimal, vec![]).unwrap();
    m.initialize_all().await.unwrap();
    m.start_all().await.unwrap();
    let health = m.health_check_all().await;
    assert_eq!(health.len(), 1);
    assert_eq!(health[0].0, "minimal");
    assert!(health[0].1.is_ok());
}

#[tokio::test]
async fn health_check_reports_per_component_and_skips_unready() {
    let m = TuiLifecycleManager::new();
    let l = log();
    let mut sick = Probe::new("sick", &l);
    sick.fail_health = true;
    m.register_component(sick, vec![]).unwrap();
    m.register_component(Probe::new("well", &l), vec![])
        .unwrap();
    assert!(m.health_check_all().await.is_empty());
    m.initialize_all().await.unwrap();
    let results = m.health_check_all().await;
    assert_eq!(results.len(), 2);
    for (name, res) in results {
        match name.as_str() {
            "sick" => assert_eq!(res.unwrap_err().to_string(), "unhealthy"),
            "well" => assert!(res.is_ok()),
            other => panic!("unexpected {other}"),
        }
    }
}

#[tokio::test]
async fn stop_all_runs_in_reverse_order_and_marks_shut_down() {
    let m = TuiLifecycleManager::new();
    let l = log();
    m.register_component(Probe::new("one", &l), vec![]).unwrap();
    m.register_component(Probe::new("two", &l), vec![]).unwrap();
    m.initialize_all().await.unwrap();
    l.lock().unwrap().clear();
    m.stop_all().await.unwrap();
    assert_eq!(*l.lock().unwrap(), vec!["stop:two", "stop:one"]);
    assert_eq!(
        m.get_component_state("one"),
        Some(TuiLifecycleState::ShutDown)
    );
    assert_eq!(
        m.get_component_state("two"),
        Some(TuiLifecycleState::ShutDown)
    );
}

#[tokio::test]
async fn stop_failure_does_not_abort_remaining_components() {
    let m = TuiLifecycleManager::new();
    let l = log();
    m.register_component(Probe::new("one", &l), vec![]).unwrap();
    let mut bad = Probe::new("two", &l);
    bad.fail_stop = true;
    m.register_component(bad, vec![]).unwrap();
    m.initialize_all().await.unwrap();
    l.lock().unwrap().clear();
    m.stop_all().await.unwrap();
    assert_eq!(*l.lock().unwrap(), vec!["stop:two", "stop:one"]);
    assert_eq!(
        m.get_component_state("one"),
        Some(TuiLifecycleState::ShutDown)
    );
    assert_eq!(
        m.get_component_state("two"),
        Some(TuiLifecycleState::ShuttingDown)
    );
}

#[test]
fn container_helpers_report_missing_manager() {
    let container = ricecoder_di::DIContainer::new();
    assert!(get_lifecycle_manager_from_container(&container).is_none());
    let err = register_component_with_container(&container, Minimal, vec![])
        .unwrap_err()
        .to_string();
    assert!(err.contains("not found"), "{err}");
}

#[test]
#[allow(deprecated)]
fn legacy_global_manager_roundtrip() {
    use ricecoder_tui::{
        get_tui_lifecycle_manager, initialize_tui_lifecycle_manager, register_tui_component,
    };
    let created = initialize_tui_lifecycle_manager();
    let fetched = get_tui_lifecycle_manager().expect("manager set");
    assert!(Arc::ptr_eq(&created, &fetched) || fetched.get_all_component_states().len() <= 1);
    register_tui_component(Minimal, vec![]).unwrap();
}

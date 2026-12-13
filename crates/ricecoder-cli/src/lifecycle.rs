//! Component lifecycle management
//!
//! This module provides lifecycle management for application components,
//! ensuring proper startup, initialization, and shutdown procedures.

use std::sync::{Arc, OnceLock, RwLock};

use ricecoder_di::DIContainer;
use tracing::{debug, info, warn};

/// Component lifecycle states
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleState {
    /// Component is not yet initialized
    Uninitialized,
    /// Component is initializing
    Initializing,
    /// Component is ready to use
    Ready,
    /// Component is shutting down
    ShuttingDown,
    /// Component has shut down
    ShutDown,
    /// Component encountered an error
    Error,
}

/// Component lifecycle trait
#[async_trait::async_trait]
pub trait LifecycleComponent: Send + Sync {
    /// Get the component name
    fn name(&self) -> &'static str;

    /// Initialize the component
    async fn initialize(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;

    /// Start the component (if it has background tasks)
    async fn start(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }

    /// Stop the component
    async fn stop(&mut self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }

    /// Check if component is healthy
    async fn health_check(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }
}

/// Component registration info
#[derive(Clone)]
struct ComponentInfo {
    component: Arc<RwLock<dyn LifecycleComponent>>,
    state: LifecycleState,
    dependencies: Vec<String>,
}

/// Component lifecycle manager
pub struct LifecycleManager {
    components: RwLock<Vec<ComponentInfo>>,
}

impl LifecycleManager {
    /// Create a new lifecycle manager
    pub fn new() -> Self {
        Self {
            components: RwLock::new(Vec::new()),
        }
    }

    /// Register a component with optional dependencies
    pub fn register_component<C>(
        &self,
        component: C,
        dependencies: Vec<String>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
    where
        C: LifecycleComponent + 'static,
    {
        let info = ComponentInfo {
            component: Arc::new(RwLock::new(component)),
            state: LifecycleState::Uninitialized,
            dependencies,
        };

        let mut components = self.components.write().unwrap();
        components.push(info.clone());

        info!(
            "Registered component: {}",
            info.component.read().unwrap().name()
        );
        Ok(())
    }

    /// Initialize all components in dependency order
    pub async fn initialize_all(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        info!("Initializing all components...");

        // Sort components by dependencies (simple topological sort)
        self.sort_by_dependencies()?;

        let components_guard = self.components.read().unwrap();
        let components: Vec<_> = components_guard
            .iter()
            .map(|info| info.component.clone())
            .collect();
        drop(components_guard);

        for comp_arc in components.into_iter() {
            let name = comp_arc.read().unwrap().name();

            debug!("Initializing component: {}", name);

            // Update state before taking the write lock: the state update reads
            // every component, which would deadlock against our own write guard
            self.update_component_state(name, LifecycleState::Initializing);

            let mut component = comp_arc.write().unwrap();
            match component.initialize().await {
                Ok(()) => {
                    debug!("Component initialized successfully: {}", name);
                    drop(component);
                    self.update_component_state(name, LifecycleState::Ready);
                }
                Err(e) => {
                    warn!("Component initialization failed: {} - {}", name, e);
                    drop(component);
                    self.update_component_state(name, LifecycleState::Error);
                    return Err(e);
                }
            }
        }

        info!("All components initialized successfully");
        Ok(())
    }

    /// Start all components
    pub async fn start_all(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        info!("Starting all components...");

        let components = self.components.read().unwrap();

        for info in components.iter() {
            if info.state != LifecycleState::Ready {
                continue;
            }

            let mut component = info.component.write().unwrap();
            let name = component.name();

            debug!("Starting component: {}", name);

            match component.start().await {
                Ok(()) => {
                    debug!("Component started successfully: {}", name);
                }
                Err(e) => {
                    warn!("Component start failed: {} - {}", name, e);
                    return Err(e);
                }
            }
        }

        info!("All components started successfully");
        Ok(())
    }

    /// Stop all components in reverse order
    pub async fn stop_all(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        info!("Stopping all components...");

        let components_guard = self.components.read().unwrap();
        let components: Vec<_> = components_guard
            .iter()
            .map(|info| info.component.clone())
            .collect();
        drop(components_guard);

        // Stop in reverse order
        for comp_arc in components.into_iter().rev() {
            let mut component = comp_arc.write().unwrap();
            let name = component.name();
            info!("Stopping component: {}", name);
            if let Err(e) = component.stop().await {
                warn!("Component stop failed: {} - {}", name, e);
            }
        }

        info!("All components stopped");
        Ok(())
    }

    /// Perform health checks on all components
    pub async fn health_check_all(
        &self,
    ) -> Vec<(String, Result<(), Box<dyn std::error::Error + Send + Sync>>)> {
        let components_guard = self.components.read().unwrap();
        let infos: Vec<_> = components_guard.iter().cloned().collect();
        drop(components_guard);
        let mut results = Vec::new();

        for info in infos.into_iter() {
            if info.state != LifecycleState::Ready {
                continue;
            }

            let component = info.component.read().unwrap();
            let name = component.name().to_string();

            let result = component.health_check().await;
            results.push((name, result));
        }

        results
    }

    /// Get component state
    pub fn get_component_state(&self, name: &str) -> Option<LifecycleState> {
        let components = self.components.read().unwrap();
        components
            .iter()
            .find(|info| info.component.read().unwrap().name() == name)
            .map(|info| info.state)
    }

    /// Get all component states
    pub fn get_all_component_states(&self) -> Vec<(String, LifecycleState)> {
        let components = self.components.read().unwrap();
        components
            .iter()
            .map(|info| {
                let name = info.component.read().unwrap().name().to_string();
                (name, info.state)
            })
            .collect()
    }

    /// Update component state
    fn update_component_state(&self, name: &str, state: LifecycleState) {
        let mut components = self.components.write().unwrap();
        if let Some(info) = components
            .iter_mut()
            .find(|info| info.component.read().unwrap().name() == name)
        {
            info.state = state;
        }
    }

    /// Sort components by dependencies (simple topological sort)
    fn sort_by_dependencies(&self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // For now, just ensure components with dependencies come after their dependencies
        // A full topological sort would be more complex
        let mut components = self.components.write().unwrap();

        // Simple bubble sort by dependency count (components with fewer dependencies first)
        for i in 0..components.len() {
            for j in 0..components.len() - i - 1 {
                if components[j].dependencies.len() > components[j + 1].dependencies.len() {
                    components.swap(j, j + 1);
                }
            }
        }

        Ok(())
    }
}

impl Default for LifecycleManager {
    fn default() -> Self {
        Self::new()
    }
}

// =============================================================================
// DI-based API (Preferred)
// =============================================================================

/// Get the lifecycle manager from a DI container
///
/// This is the preferred way to access the lifecycle manager.
/// The container should be passed through the application.
pub fn get_lifecycle_manager_from_container(
    container: &ricecoder_di::DIContainer,
) -> Option<Arc<LifecycleManager>> {
    container.resolve::<LifecycleManager>().ok()
}

/// Register a component with the lifecycle manager from the container
pub fn register_component_with_container<C>(
    container: &ricecoder_di::DIContainer,
    component: C,
    dependencies: Vec<String>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    C: LifecycleComponent + 'static,
{
    if let Some(manager) = get_lifecycle_manager_from_container(container) {
        manager.register_component(component, dependencies)
    } else {
        Err("LifecycleManager not found in container".into())
    }
}

// =============================================================================
// Legacy API - Kept for backward compatibility during migration
// =============================================================================

/// Legacy: Global lifecycle manager
///
/// **DEPRECATED**: Use `get_lifecycle_manager_from_container()` instead.
#[deprecated(
    since = "0.2.0",
    note = "Use get_lifecycle_manager_from_container() with explicit container"
)]
static LIFECYCLE_MANAGER: OnceLock<Arc<LifecycleManager>> = OnceLock::new();

/// Legacy: Initialize the global lifecycle manager
///
/// **DEPRECATED**: The lifecycle manager is now registered as a DI service.
/// Use `container.resolve::<LifecycleManager>()` instead.
#[deprecated(since = "0.2.0", note = "Lifecycle manager is now a DI service")]
#[allow(deprecated)]
pub fn initialize_lifecycle_manager() -> Arc<LifecycleManager> {
    let manager = Arc::new(LifecycleManager::new());
    let _ = LIFECYCLE_MANAGER.set(manager.clone());
    manager
}

/// Legacy: Get the global lifecycle manager
///
/// **DEPRECATED**: Use `get_lifecycle_manager_from_container()` instead.
#[deprecated(
    since = "0.2.0",
    note = "Use get_lifecycle_manager_from_container() instead"
)]
#[allow(deprecated)]
pub fn get_lifecycle_manager() -> Option<Arc<LifecycleManager>> {
    LIFECYCLE_MANAGER.get().cloned()
}

/// Legacy: Register a component with the global lifecycle manager
///
/// **DEPRECATED**: Use `register_component_with_container()` instead.
#[deprecated(
    since = "0.2.0",
    note = "Use register_component_with_container() instead"
)]
#[allow(deprecated)]
pub fn register_component<C>(
    component: C,
    dependencies: Vec<String>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>>
where
    C: LifecycleComponent + 'static,
{
    if let Some(manager) = get_lifecycle_manager() {
        manager.register_component(component, dependencies)
    } else {
        Err("Lifecycle manager not initialized".into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    use super::*;

    type BoxErr = Box<dyn std::error::Error + Send + Sync>;

    struct Probe {
        name: &'static str,
        fail_init: bool,
        fail_health: bool,
        events: Arc<std::sync::Mutex<Vec<String>>>,
        starts: Arc<AtomicUsize>,
    }

    impl Probe {
        fn new(name: &'static str, events: &Arc<std::sync::Mutex<Vec<String>>>) -> Self {
            Self {
                name,
                fail_init: false,
                fail_health: false,
                events: events.clone(),
                starts: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    #[async_trait::async_trait]
    impl LifecycleComponent for Probe {
        fn name(&self) -> &'static str {
            self.name
        }

        async fn initialize(&mut self) -> Result<(), BoxErr> {
            self.events
                .lock()
                .unwrap()
                .push(format!("init:{}", self.name));
            if self.fail_init {
                Err("init failed".into())
            } else {
                Ok(())
            }
        }

        async fn start(&mut self) -> Result<(), BoxErr> {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn stop(&mut self) -> Result<(), BoxErr> {
            self.events
                .lock()
                .unwrap()
                .push(format!("stop:{}", self.name));
            Ok(())
        }

        async fn health_check(&self) -> Result<(), BoxErr> {
            if self.fail_health {
                Err("unhealthy".into())
            } else {
                Ok(())
            }
        }
    }

    fn run_with_timeout<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .expect("operation deadlocked")
    }

    fn block_on<F: std::future::Future<Output = T>, T>(f: F) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn registered_components_start_uninitialized() {
        let events = Arc::default();
        let m = LifecycleManager::new();
        m.register_component(Probe::new("a", &events), vec![])
            .unwrap();
        m.register_component(Probe::new("b", &events), vec!["a".into()])
            .unwrap();
        assert_eq!(
            m.get_component_state("a"),
            Some(LifecycleState::Uninitialized)
        );
        assert_eq!(m.get_component_state("missing"), None);
        assert_eq!(
            m.get_all_component_states(),
            vec![
                ("a".to_string(), LifecycleState::Uninitialized),
                ("b".to_string(), LifecycleState::Uninitialized)
            ]
        );
    }

    #[test]
    fn initialize_orders_by_dependency_count_and_marks_ready() {
        let events: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let ev = events.clone();
        let states = run_with_timeout(move || {
            let m = LifecycleManager::new();
            m.register_component(Probe::new("child", &ev), vec!["root".into()])
                .unwrap();
            m.register_component(Probe::new("root", &ev), vec![])
                .unwrap();
            block_on(m.initialize_all()).unwrap();
            m.get_all_component_states()
        });
        assert_eq!(*events.lock().unwrap(), vec!["init:root", "init:child"]);
        assert!(states.iter().all(|(_, s)| *s == LifecycleState::Ready));
    }

    #[test]
    fn failed_initialization_marks_error_and_stops() {
        let events: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let ev = events.clone();
        let (err, state_bad, state_next) = run_with_timeout(move || {
            let m = LifecycleManager::new();
            let mut bad = Probe::new("bad", &ev);
            bad.fail_init = true;
            m.register_component(bad, vec![]).unwrap();
            m.register_component(Probe::new("next", &ev), vec![])
                .unwrap();
            let err = block_on(m.initialize_all()).unwrap_err().to_string();
            (
                err,
                m.get_component_state("bad"),
                m.get_component_state("next"),
            )
        });
        assert_eq!(err, "init failed");
        assert_eq!(state_bad, Some(LifecycleState::Error));
        assert_eq!(state_next, Some(LifecycleState::Uninitialized));
        assert_eq!(*events.lock().unwrap(), vec!["init:bad"]);
    }

    #[test]
    fn start_only_touches_ready_components_and_stop_runs_in_reverse() {
        let events: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let ev = events.clone();
        let started = run_with_timeout(move || {
            let m = LifecycleManager::new();
            let a = Probe::new("a", &ev);
            let a_starts = a.starts.clone();
            let b = Probe::new("b", &ev);
            let b_starts = b.starts.clone();
            m.register_component(a, vec![]).unwrap();
            block_on(m.start_all()).unwrap();
            let before = a_starts.load(Ordering::SeqCst);
            block_on(m.initialize_all()).unwrap();
            m.register_component(b, vec![]).unwrap();
            block_on(m.start_all()).unwrap();
            block_on(m.stop_all()).unwrap();
            (
                before,
                a_starts.load(Ordering::SeqCst),
                b_starts.load(Ordering::SeqCst),
            )
        });
        assert_eq!(started, (0, 1, 0));
        assert_eq!(*events.lock().unwrap(), vec!["init:a", "stop:b", "stop:a"]);
    }

    #[test]
    fn health_check_reports_ready_components_only() {
        let events = Arc::default();
        let results = run_with_timeout(move || {
            let m = LifecycleManager::new();
            let mut sick = Probe::new("sick", &events);
            sick.fail_health = true;
            m.register_component(Probe::new("well", &events), vec![])
                .unwrap();
            m.register_component(sick, vec![]).unwrap();
            assert!(block_on(m.health_check_all()).is_empty());
            block_on(m.initialize_all()).unwrap();
            block_on(m.health_check_all())
                .into_iter()
                .map(|(n, r)| (n, r.is_ok()))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            results,
            vec![("well".to_string(), true), ("sick".to_string(), false)]
        );
    }

    #[test]
    fn container_helpers_resolve_the_manager_service() {
        let container = ricecoder_di::create_application_container().unwrap();
        assert!(get_lifecycle_manager_from_container(&container).is_some());
        let events = Arc::default();
        register_component_with_container(&container, Probe::new("x", &events), vec![]).unwrap();
        let m = get_lifecycle_manager_from_container(&container).unwrap();
        assert_eq!(
            m.get_component_state("x"),
            Some(LifecycleState::Uninitialized)
        );
    }

    #[test]
    #[allow(deprecated)]
    fn legacy_global_manager_round_trip() {
        let events = Arc::default();
        let m = initialize_lifecycle_manager();
        assert!(get_lifecycle_manager().is_some());
        register_component(Probe::new("legacy", &events), vec![]).unwrap();
        assert_eq!(
            m.get_component_state("legacy"),
            Some(LifecycleState::Uninitialized)
        );
    }
}

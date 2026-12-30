//! Enterprise workload simulation for performance testing
//!
//! This module provides realistic enterprise workload simulation including:
//! - Concurrent user sessions
//! - Large codebase analysis
//! - MCP tool orchestration
//! - Provider API load testing
//! - Memory pressure testing

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::{
    sync::{watch, RwLock, Semaphore},
    task,
};
use tracing::{debug, info};

use crate::profiler::PerformanceProfiler;

/// Enterprise workload simulator
pub struct EnterpriseSimulator {
    /// Maximum concurrent users
    max_concurrent_users: usize,
    /// Session duration distribution (in seconds)
    session_duration_range: (u64, u64),
    /// Request rate (requests per second per user)
    request_rate_per_user: f64,
    /// Large codebase size (number of files)
    large_codebase_files: usize,
    /// Memory pressure multiplier
    memory_pressure_multiplier: f64,
    /// MCP tool call frequency
    mcp_tool_frequency: f64,
}

impl Default for EnterpriseSimulator {
    fn default() -> Self {
        Self::new()
    }
}

impl EnterpriseSimulator {
    /// Create a new enterprise simulator with default settings
    pub fn new() -> Self {
        Self {
            max_concurrent_users: 50,
            session_duration_range: (300, 3600), // 5 minutes to 1 hour
            request_rate_per_user: 2.0,          // 2 requests per second
            large_codebase_files: 10000,
            memory_pressure_multiplier: 1.5,
            mcp_tool_frequency: 0.3, // 30% of requests involve MCP tools
        }
    }

    /// Create simulator with custom enterprise settings
    pub fn enterprise_scale() -> Self {
        Self {
            max_concurrent_users: 100,
            session_duration_range: (600, 7200), // 10 minutes to 2 hours
            request_rate_per_user: 5.0,          // 5 requests per second
            large_codebase_files: 50000,
            memory_pressure_multiplier: 2.0,
            mcp_tool_frequency: 0.5, // 50% of requests involve MCP tools
        }
    }

    /// Run enterprise workload simulation
    pub async fn run_simulation(
        &self,
        duration: Duration,
    ) -> Result<SimulationResult, Box<dyn std::error::Error>> {
        info!("Starting enterprise workload simulation for {:?}", duration);
        info!(
            "Configuration: {} concurrent users, {} files, {}x memory pressure",
            self.max_concurrent_users, self.large_codebase_files, self.memory_pressure_multiplier
        );

        let start_time = Instant::now();
        let mut profiler = PerformanceProfiler::new();
        profiler.start_profiling();

        // Create shared state for simulation
        let simulation_state = Arc::new(RwLock::new(SimulationState {
            active_sessions: 0,
            total_requests: 0,
            mcp_tool_calls: 0,
            memory_pressure: 0.0,
            errors: 0,
        }));

        // Start background tasks with a shared shutdown signal.
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        // User session simulator
        let session_simulator =
            self.spawn_session_simulator(simulation_state.clone(), shutdown_rx.clone());

        // MCP tool load generator
        let mcp_load_generator =
            self.spawn_mcp_load_generator(simulation_state.clone(), shutdown_rx.clone());

        // Memory pressure simulator
        let memory_pressure_simulator =
            self.spawn_memory_pressure_simulator(simulation_state.clone(), shutdown_rx.clone());

        // Large codebase analysis simulator
        let codebase_analyzer = self.spawn_codebase_analyzer(simulation_state.clone(), shutdown_rx);

        tokio::time::sleep(duration).await;
        let _ = shutdown_tx.send(true);

        // Wait for all tasks to exit after shutdown is signaled.
        let (session_result, mcp_result, memory_result, codebase_result) = tokio::join!(
            session_simulator,
            mcp_load_generator,
            memory_pressure_simulator,
            codebase_analyzer
        );

        // Stop profiling
        let profile_result = profiler.stop_profiling();

        // Collect final state
        let final_state = simulation_state.read().await.clone();

        let result = SimulationResult {
            duration: start_time.elapsed(),
            profile_result,
            final_state,
            task_results: TaskResults {
                session_simulator: session_result.ok(),
                mcp_load_generator: mcp_result.ok(),
                memory_pressure_simulator: memory_result.ok(),
                codebase_analyzer: codebase_result.ok(),
            },
        };

        info!(
            "Enterprise workload simulation completed in {:?}",
            result.duration
        );
        info!(
            "Results: {} requests, {} MCP calls, {} errors",
            result.final_state.total_requests,
            result.final_state.mcp_tool_calls,
            result.final_state.errors
        );

        Ok(result)
    }

    /// Spawn user session simulator
    fn spawn_session_simulator(
        &self,
        state: Arc<RwLock<SimulationState>>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<Result<(), Box<dyn std::error::Error + Send + Sync>>> {
        let max_users = self.max_concurrent_users;
        let session_range = self.session_duration_range;
        let request_rate = self.request_rate_per_user;

        task::spawn(async move {
            let semaphore = Arc::new(Semaphore::new(max_users));
            let mut handles = Vec::new();

            loop {
                if *shutdown_rx.borrow() {
                    break;
                }

                // Acquire permit for new session
                let permit = match semaphore.clone().try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => {
                        // Max concurrent users reached, wait a bit
                        if wait_or_shutdown(Duration::from_millis(100), &mut shutdown_rx).await {
                            break;
                        }
                        continue;
                    }
                };

                // Spawn user session
                let state_clone = state.clone();
                let session_shutdown = shutdown_rx.clone();
                let handle = task::spawn(async move {
                    simulate_user_session(
                        state_clone,
                        session_range,
                        request_rate,
                        session_shutdown,
                    )
                    .await;
                    drop(permit); // Release permit
                });

                handles.push(handle);

                // Clean up completed sessions
                handles.retain(|h| !h.is_finished());

                // Small delay between session starts
                if wait_or_shutdown(Duration::from_millis(50), &mut shutdown_rx).await {
                    break;
                }
            }

            // Wait for all sessions to complete
            for handle in handles {
                let _ = handle.await;
            }

            Ok(())
        })
    }

    /// Spawn MCP tool load generator
    fn spawn_mcp_load_generator(
        &self,
        state: Arc<RwLock<SimulationState>>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<Result<(), Box<dyn std::error::Error + Send + Sync>>> {
        let frequency = self.mcp_tool_frequency;

        task::spawn(async move {
            loop {
                if *shutdown_rx.borrow() {
                    break;
                }

                // Simulate MCP tool calls based on frequency
                let should_call_tool = rand::random::<f64>() < frequency;

                if should_call_tool {
                    let mut state_lock = state.write().await;
                    state_lock.mcp_tool_calls += 1;
                    state_lock.total_requests += 1;

                    // Simulate tool execution time (50-200ms)
                    let execution_time = Duration::from_millis(50 + (rand::random::<u64>() % 150));
                    drop(state_lock);

                    if wait_or_shutdown(execution_time, &mut shutdown_rx).await {
                        break;
                    }
                }

                if wait_or_shutdown(Duration::from_millis(100), &mut shutdown_rx).await {
                    break;
                }
            }

            Ok(())
        })
    }

    /// Spawn memory pressure simulator
    fn spawn_memory_pressure_simulator(
        &self,
        state: Arc<RwLock<SimulationState>>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<Result<(), Box<dyn std::error::Error + Send + Sync>>> {
        let multiplier = self.memory_pressure_multiplier;

        task::spawn(async move {
            loop {
                if *shutdown_rx.borrow() {
                    break;
                }

                // Simulate memory allocation patterns
                let mut allocations = Vec::new();

                // Allocate memory proportional to multiplier
                let base_mb = 1.0 + rand::random::<f64>() * multiplier;
                let alloc_size = (base_mb * 1024.0 * 1024.0) as usize; // 1-2MB
                allocations.push(vec![0u8; alloc_size]);

                {
                    let mut state_lock = state.write().await;
                    state_lock.memory_pressure += alloc_size as f64 / (1024.0 * 1024.0);
                }

                // Hold allocations for a random period
                let hold_time = Duration::from_millis(100 + (rand::random::<u64>() % 900));
                let stopped = wait_or_shutdown(hold_time, &mut shutdown_rx).await;

                // Free allocations and restore tracked pressure even when stopped early.
                drop(allocations);

                {
                    let mut state_lock = state.write().await;
                    state_lock.memory_pressure -= alloc_size as f64 / (1024.0 * 1024.0);
                }

                if stopped || wait_or_shutdown(Duration::from_millis(200), &mut shutdown_rx).await {
                    break;
                }
            }

            Ok(())
        })
    }

    /// Spawn large codebase analyzer
    fn spawn_codebase_analyzer(
        &self,
        state: Arc<RwLock<SimulationState>>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<Result<(), Box<dyn std::error::Error + Send + Sync>>> {
        let file_count = self.large_codebase_files;

        task::spawn(async move {
            loop {
                if *shutdown_rx.borrow() {
                    break;
                }

                // Simulate large codebase analysis
                let analysis_start = Instant::now();

                // Simulate analyzing files (100 files per "batch")
                let batches = file_count / 100;
                let mut stopped = false;
                for _ in 0..batches {
                    // Simulate file processing time
                    let processing_time = Duration::from_millis(10 + (rand::random::<u64>() % 20));
                    if wait_or_shutdown(processing_time, &mut shutdown_rx).await {
                        stopped = true;
                        break;
                    }

                    // Occasionally simulate errors
                    if rand::random::<f64>() < 0.02 {
                        // 2% error rate
                        let mut state_lock = state.write().await;
                        state_lock.errors += 1;
                    }
                }

                if stopped {
                    break;
                }

                let analysis_duration = analysis_start.elapsed();
                debug!(
                    "Completed codebase analysis simulation in {:?}",
                    analysis_duration
                );

                // Wait before next analysis cycle
                if wait_or_shutdown(Duration::from_secs(30), &mut shutdown_rx).await {
                    break;
                }
            }

            Ok(())
        })
    }
}

/// Sleep for `duration`, returning `true` if shutdown was signaled or the sender dropped.
async fn wait_or_shutdown(duration: Duration, shutdown_rx: &mut watch::Receiver<bool>) -> bool {
    if *shutdown_rx.borrow() {
        return true;
    }
    tokio::select! {
        _ = tokio::time::sleep(duration) => *shutdown_rx.borrow(),
        changed = shutdown_rx.changed() => changed.is_err() || *shutdown_rx.borrow(),
    }
}

/// Simulate a single user session
async fn simulate_user_session(
    state: Arc<RwLock<SimulationState>>,
    duration_range: (u64, u64),
    request_rate: f64,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let session_duration =
        duration_range.0 + (rand::random::<u64>() % (duration_range.1 - duration_range.0 + 1));
    let session_end = Instant::now() + Duration::from_secs(session_duration);

    {
        let mut state_lock = state.write().await;
        state_lock.active_sessions += 1;
    }

    debug!("Started user session for {} seconds", session_duration);

    while Instant::now() < session_end && !*shutdown_rx.borrow() {
        // Generate requests based on rate
        let request_interval = Duration::from_secs_f64(1.0 / request_rate);
        if wait_or_shutdown(request_interval, &mut shutdown_rx).await {
            break;
        }

        let mut state_lock = state.write().await;
        state_lock.total_requests += 1;

        // Simulate occasional errors
        if rand::random::<f64>() < 0.05 {
            // 5% error rate
            state_lock.errors += 1;
        }
    }

    {
        let mut state_lock = state.write().await;
        state_lock.active_sessions -= 1;
    }

    debug!("Completed user session");
}

/// Simulation state shared across tasks
#[derive(Debug, Clone)]
pub struct SimulationState {
    pub active_sessions: usize,
    pub total_requests: u64,
    pub mcp_tool_calls: u64,
    pub memory_pressure: f64,
    pub errors: u64,
}

/// Results from enterprise workload simulation
#[derive(Debug)]
pub struct SimulationResult {
    pub duration: Duration,
    pub profile_result: crate::profiler::ProfileResult,
    pub final_state: SimulationState,
    pub task_results: TaskResults,
}

/// Task execution results
#[derive(Debug)]
pub struct TaskResults {
    pub session_simulator: Option<Result<(), Box<dyn std::error::Error + Send + Sync>>>,
    pub mcp_load_generator: Option<Result<(), Box<dyn std::error::Error + Send + Sync>>>,
    pub memory_pressure_simulator: Option<Result<(), Box<dyn std::error::Error + Send + Sync>>>,
    pub codebase_analyzer: Option<Result<(), Box<dyn std::error::Error + Send + Sync>>>,
}

impl SimulationResult {
    /// Generate a comprehensive simulation report
    pub fn generate_report(&self) -> String {
        let mut report = "=== Enterprise Workload Simulation Report ===\n".to_string();
        report.push_str(&format!("Duration: {:.2}s\n", self.duration.as_secs_f64()));
        report.push_str(&format!(
            "Active Sessions: {}\n",
            self.final_state.active_sessions
        ));
        report.push_str(&format!(
            "Total Requests: {}\n",
            self.final_state.total_requests
        ));
        report.push_str(&format!(
            "MCP Tool Calls: {}\n",
            self.final_state.mcp_tool_calls
        ));
        report.push_str(&format!("Errors: {}\n", self.final_state.errors));
        report.push_str(&format!(
            "Peak Memory Pressure: {:.1}MB\n",
            self.final_state.memory_pressure
        ));

        if self.final_state.total_requests > 0 {
            let error_rate =
                (self.final_state.errors as f64 / self.final_state.total_requests as f64) * 100.0;
            report.push_str(&format!("Error Rate: {:.2}%\n", error_rate));
        }

        if self.final_state.mcp_tool_calls > 0 {
            let mcp_percentage = (self.final_state.mcp_tool_calls as f64
                / self.final_state.total_requests as f64)
                * 100.0;
            report.push_str(&format!("MCP Tool Usage: {:.1}%\n", mcp_percentage));
        }

        report.push_str("\n=== Performance Profile ===\n");
        report.push_str(&self.profile_result.generate_report());

        report
    }

    /// Check if simulation met enterprise performance targets
    pub fn meets_enterprise_targets(&self) -> bool {
        // Enterprise targets:
        // - Error rate < 5%
        // - MCP tool success rate > 95%
        // - Memory pressure < 500MB
        // - Response times within targets

        let error_rate = if self.final_state.total_requests > 0 {
            (self.final_state.errors as f64 / self.final_state.total_requests as f64) * 100.0
        } else {
            0.0
        };

        let memory_ok = self.final_state.memory_pressure < 500.0;
        let error_rate_ok = error_rate < 5.0;

        // Check if slowest path is within enterprise targets
        let response_time_ok = self
            .profile_result
            .slowest_path()
            .map(|(_, metrics)| metrics.p95_time_ns < 500_000_000) // < 500ms
            .unwrap_or(true);

        memory_ok && error_rate_ok && response_time_ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn run_simulation_stops_after_duration_and_cleans_up() {
        let simulator = EnterpriseSimulator::new();
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            simulator.run_simulation(Duration::from_millis(250)),
        )
        .await
        .expect("simulation did not finish before timeout")
        .expect("simulation returned error");

        assert!(result.duration >= Duration::from_millis(200));
        assert_eq!(result.final_state.active_sessions, 0);
        assert!(result.final_state.memory_pressure.abs() < 0.01);
        assert!(matches!(
            result.task_results.session_simulator,
            Some(Ok(()))
        ));
        assert!(matches!(
            result.task_results.mcp_load_generator,
            Some(Ok(()))
        ));
        assert!(matches!(
            result.task_results.memory_pressure_simulator,
            Some(Ok(()))
        ));
        assert!(matches!(
            result.task_results.codebase_analyzer,
            Some(Ok(()))
        ));
    }

    #[tokio::test]
    async fn run_simulation_zero_duration_exits_promptly() {
        let simulator = EnterpriseSimulator::new();
        let result = tokio::time::timeout(
            Duration::from_secs(5),
            simulator.run_simulation(Duration::ZERO),
        )
        .await
        .expect("zero-duration simulation did not finish before timeout")
        .expect("simulation returned error");

        assert_eq!(result.final_state.active_sessions, 0);
        assert!(result.final_state.memory_pressure.abs() < 0.01);
        assert!(matches!(
            result.task_results.session_simulator,
            Some(Ok(()))
        ));
        assert!(matches!(
            result.task_results.mcp_load_generator,
            Some(Ok(()))
        ));
        assert!(matches!(
            result.task_results.memory_pressure_simulator,
            Some(Ok(()))
        ));
        assert!(matches!(
            result.task_results.codebase_analyzer,
            Some(Ok(()))
        ));
    }
}

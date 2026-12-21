//! Async processing optimizations and Tokio task scheduling
//!
//! This module provides optimizations for async processing including:
//! - Task scheduling and prioritization
//! - Concurrent execution limits
//! - Resource-aware task spawning
//! - Async processing pipelines

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use futures::FutureExt;
use tokio::{
    sync::{Mutex, RwLock, Semaphore},
    task::{self, JoinHandle},
};
use tracing::{debug, info};

/// Task priority levels
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskPriority {
    Critical = 0,
    High = 1,
    Normal = 2,
    Low = 3,
}

/// Async task with priority and metadata
pub struct PrioritizedTask {
    pub id: String,
    pub priority: TaskPriority,
    pub task: Box<dyn Fn() -> futures::future::BoxFuture<'static, ()> + Send + 'static>,
    pub created_at: Instant,
    pub metadata: HashMap<String, String>,
}

impl PrioritizedTask {
    pub fn new<F, Fut>(
        id: String,
        priority: TaskPriority,
        task: F,
        metadata: HashMap<String, String>,
    ) -> Self
    where
        F: Fn() -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        Self {
            id,
            priority,
            task: Box::new(move || task().boxed()),
            created_at: Instant::now(),
            metadata,
        }
    }
}

/// Async task scheduler with prioritization
pub struct TaskScheduler {
    // Mutex, not RwLock: queued task closures are Send but not Sync
    task_queue: Arc<Mutex<HashMap<TaskPriority, VecDeque<PrioritizedTask>>>>,
    concurrency_limit: Arc<Semaphore>,
    active_tasks: Arc<RwLock<HashMap<String, JoinHandle<()>>>>,
    max_queue_size: usize,
    task_counter: Arc<std::sync::atomic::AtomicU64>,
}

impl TaskScheduler {
    /// Create a new task scheduler
    pub fn new(max_concurrent: usize, max_queue_size: usize) -> Self {
        let mut task_queue = HashMap::new();
        for &priority in &[
            TaskPriority::Critical,
            TaskPriority::High,
            TaskPriority::Normal,
            TaskPriority::Low,
        ] {
            task_queue.insert(priority, VecDeque::new());
        }

        Self {
            task_queue: Arc::new(Mutex::new(task_queue)),
            concurrency_limit: Arc::new(Semaphore::new(max_concurrent)),
            active_tasks: Arc::new(RwLock::new(HashMap::new())),
            max_queue_size,
            task_counter: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    /// Schedule a task with priority
    pub async fn schedule_task(&self, task: PrioritizedTask) -> Result<String, TaskSchedulerError> {
        let task_id = task.id.clone();

        let mut queue = self.task_queue.lock().await;

        // Check queue size limits
        let total_queued = queue.values().map(|q| q.len()).sum::<usize>();
        if total_queued >= self.max_queue_size {
            return Err(TaskSchedulerError::QueueFull);
        }

        // Add to appropriate priority queue
        if let Some(priority_queue) = queue.get_mut(&task.priority) {
            let priority = task.priority;
            priority_queue.push_back(task);
            debug!("Scheduled task {} with priority {:?}", task_id, priority);
        } else {
            return Err(TaskSchedulerError::InvalidPriority);
        }

        // Try to start processing if possible
        drop(queue);
        self.try_process_next_task().await;

        Ok(task_id)
    }

    /// Process the next highest priority task
    async fn try_process_next_task(&self) {
        // Acquire concurrency permit (await if necessary)
        let permit = self.concurrency_limit.clone().acquire_owned().await;

        let task = {
            let mut queue = self.task_queue.lock().await;

            // Find highest priority non-empty queue
            let mut found_task = None;
            for priority in &[
                TaskPriority::Critical,
                TaskPriority::High,
                TaskPriority::Normal,
                TaskPriority::Low,
            ] {
                if let Some(priority_queue) = queue.get_mut(priority) {
                    if let Some(task) = priority_queue.pop_front() {
                        found_task = Some(task);
                        break;
                    }
                }
            }
            found_task
        };

        if let Some(task) = task {
            // Spawn the task
            let active_tasks = self.active_tasks.clone();
            let task_id = task.id.clone();
            let task_fn = task.task;

            let task_id_clone = task_id.clone();
            let handle = task::spawn(async move {
                let start_time = Instant::now();
                debug!("Starting task {}", task_id_clone);

                // Execute the task
                let future = task_fn();
                future.await;

                let duration = start_time.elapsed();
                debug!("Completed task {} in {:?}", task_id_clone, duration);

                // Remove from active tasks
                let mut active = active_tasks.write().await;
                active.remove(&task_id_clone);

                // Release permit
                drop(permit);
            });

            // Track active task
            let mut active = self.active_tasks.write().await;
            active.insert(task_id, handle);
        } else {
            // No tasks to process, release permit
            drop(permit);
        }
    }

    /// Wait for a specific task to complete
    pub async fn wait_for_task(&self, task_id: &str) -> Result<(), TaskSchedulerError> {
        let handle = {
            let mut active = self.active_tasks.write().await;
            active.remove(task_id)
        };

        if let Some(handle) = handle {
            handle.await.map_err(|_| TaskSchedulerError::TaskPanic)?;
        } else {
            // Check if task is queued
            // Release the queue lock before waiting so the dispatcher can dequeue the task
            let is_queued = {
                let queued = self.task_queue.lock().await;
                queued.values().any(|q| q.iter().any(|t| t.id == task_id))
            };

            if !is_queued {
                return Err(TaskSchedulerError::TaskNotFound);
            }

            // Task is queued but not active, wait for it to become active. The handle is taken out of the map in its
            // own scope: awaiting it under the active_tasks lock would deadlock with the task removing itself.
            let mut misses = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(10)).await;
                let handle = { self.active_tasks.write().await.remove(task_id) };
                if let Some(handle) = handle {
                    handle.await.map_err(|_| TaskSchedulerError::TaskPanic)?;
                    break;
                }
                // Neither active nor queued: it ran and removed itself between two polls. The dispatcher dequeues a
                // task before it records the handle, so a single miss may fall in that gap; two in a row mean done.
                let still_queued = {
                    let queued = self.task_queue.lock().await;
                    queued.values().any(|q| q.iter().any(|t| t.id == task_id))
                };
                if still_queued {
                    misses = 0;
                } else {
                    misses += 1;
                    if misses >= 2 {
                        break;
                    }
                }
            }
        }

        Ok(())
    }

    /// Cancel a queued or running task
    pub async fn cancel_task(&self, task_id: &str) -> Result<bool, TaskSchedulerError> {
        // Try to remove from queue first
        let mut queue = self.task_queue.lock().await;
        let mut removed_from_queue = false;

        for priority_queue in queue.values_mut() {
            if let Some(pos) = priority_queue.iter().position(|t| t.id == task_id) {
                priority_queue.remove(pos);
                removed_from_queue = true;
                break;
            }
        }

        if removed_from_queue {
            return Ok(true);
        }

        // Try to abort active task
        let mut active = self.active_tasks.write().await;
        if let Some(handle) = active.remove(task_id) {
            handle.abort();
            return Ok(true);
        }

        Err(TaskSchedulerError::TaskNotFound)
    }

    /// Get scheduler statistics
    pub async fn stats(&self) -> SchedulerStats {
        let queue = self.task_queue.lock().await;
        let active = self.active_tasks.read().await;

        let queued_tasks = queue.values().map(|q| q.len()).sum::<usize>();

        SchedulerStats {
            active_tasks: active.len(),
            queued_tasks,
            available_permits: self.concurrency_limit.available_permits(),
            total_processed: self.task_counter.load(std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// Shutdown the scheduler gracefully
    pub async fn shutdown(&self) -> Result<(), TaskSchedulerError> {
        info!("Shutting down task scheduler...");

        // Cancel all queued tasks
        let mut queue = self.task_queue.lock().await;
        for priority_queue in queue.values_mut() {
            priority_queue.clear();
        }

        // Wait for active tasks to complete
        let active_handles: Vec<JoinHandle<()>> = {
            let mut active = self.active_tasks.write().await;
            active.drain().map(|(_, h)| h).collect()
        };

        for handle in active_handles {
            let _ = handle.await;
        }

        info!("Task scheduler shutdown complete");
        Ok(())
    }
}

/// Scheduler statistics
#[derive(Debug, Clone)]
pub struct SchedulerStats {
    pub active_tasks: usize,
    pub queued_tasks: usize,
    pub available_permits: usize,
    pub total_processed: u64,
}

/// Task scheduler errors
#[derive(Debug, thiserror::Error)]
pub enum TaskSchedulerError {
    #[error("Task queue is full")]
    QueueFull,
    #[error("Invalid task priority")]
    InvalidPriority,
    #[error("Task not found")]
    TaskNotFound,
    #[error("Task panicked during execution")]
    TaskPanic,
}

/// Async processing pipeline for batch operations
pub struct AsyncPipeline<T, R> {
    processors:
        Vec<Arc<dyn Fn(T) -> futures::future::BoxFuture<'static, R> + Send + Sync + 'static>>,
    concurrency_limit: usize,
}

impl<T, R> AsyncPipeline<T, R>
where
    T: Send + 'static,
    R: Send + 'static,
{
    /// Create a new async pipeline
    pub fn new(concurrency_limit: usize) -> Self {
        Self {
            processors: Vec::new(),
            concurrency_limit,
        }
    }

    /// Add a processing stage
    pub fn add_stage<F, Fut>(mut self, processor: F) -> Self
    where
        F: Fn(T) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = R> + Send + 'static,
    {
        self.processors
            .push(Arc::new(move |input| processor(input).boxed())
                as Arc<
                    dyn Fn(T) -> futures::future::BoxFuture<'static, R> + Send + Sync + 'static,
                >);
        self
    }

    /// Process items through the pipeline
    pub async fn process_batch(&self, items: Vec<T>) -> Result<Vec<R>, AsyncPipelineError> {
        if items.is_empty() {
            return Ok(Vec::new());
        }

        let semaphore = Arc::new(Semaphore::new(self.concurrency_limit));
        let mut handles = Vec::new();

        for item in items {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| AsyncPipelineError::ConcurrencyLimitReached)?;

            let processor = self
                .processors
                .first()
                .ok_or(AsyncPipelineError::NoProcessors)?
                .clone();

            let handle = task::spawn(async move {
                let result = processor(item).await;
                drop(permit);
                result
            });

            handles.push(handle);
        }

        // Collect results
        let mut results = Vec::new();
        for handle in handles {
            results.push(handle.await.map_err(|_| AsyncPipelineError::TaskPanic)?);
        }

        Ok(results)
    }
}

/// Async pipeline errors
#[derive(Debug, thiserror::Error)]
pub enum AsyncPipelineError {
    #[error("No processors configured in pipeline")]
    NoProcessors,
    #[error("Concurrency limit reached")]
    ConcurrencyLimitReached,
    #[error("Task panicked during execution")]
    TaskPanic,
}

/// Resource-aware task spawner
pub struct ResourceAwareSpawner {
    cpu_semaphore: Arc<Semaphore>,
    memory_semaphore: Arc<Semaphore>,
    active_tasks: Arc<RwLock<HashMap<String, TaskResourceUsage>>>,
}

#[derive(Debug, Clone)]
struct TaskResourceUsage {
    cpu_cores: usize,
    memory_mb: usize,
}

impl ResourceAwareSpawner {
    /// Create a new resource-aware spawner
    pub fn new(max_cpu_cores: usize, max_memory_mb: usize) -> Self {
        Self {
            cpu_semaphore: Arc::new(Semaphore::new(max_cpu_cores)),
            memory_semaphore: Arc::new(Semaphore::new(max_memory_mb)),
            active_tasks: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Spawn a task with resource constraints
    pub async fn spawn_task<F, Fut>(
        &self,
        task_id: String,
        cpu_cores: usize,
        memory_mb: usize,
        task: F,
    ) -> Result<JoinHandle<()>, ResourceAwareSpawnerError>
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        // Acquire CPU resources
        let cpu_permits = if cpu_cores > 0 {
            Some(
                self.cpu_semaphore
                    .clone()
                    .acquire_many_owned(cpu_cores as u32)
                    .await
                    .map_err(|_| ResourceAwareSpawnerError::ResourceLimitExceeded)?,
            )
        } else {
            None
        };

        // Acquire memory resources
        let memory_permits = if memory_mb > 0 {
            Some(
                self.memory_semaphore
                    .clone()
                    .acquire_many_owned(memory_mb as u32)
                    .await
                    .map_err(|_| ResourceAwareSpawnerError::ResourceLimitExceeded)?,
            )
        } else {
            None
        };

        // Track resource usage
        {
            let mut active = self.active_tasks.write().await;
            active.insert(
                task_id.clone(),
                TaskResourceUsage {
                    cpu_cores,
                    memory_mb,
                },
            );
        }

        // Spawn the task
        let active_tasks = self.active_tasks.clone();
        let handle = task::spawn(async move {
            let start_time = Instant::now();
            debug!("Starting resource-aware task {}", task_id);

            // Execute the task
            task().await;

            let duration = start_time.elapsed();
            debug!(
                "Completed resource-aware task {} in {:?}",
                task_id, duration
            );

            // Release resources
            drop(cpu_permits);
            drop(memory_permits);

            // Remove from tracking
            let mut active = active_tasks.write().await;
            active.remove(&task_id);
        });

        Ok(handle)
    }

    /// Get current resource usage
    pub async fn current_usage(&self) -> ResourceUsage {
        let active = self.active_tasks.read().await;

        let total_cpu = active.values().map(|u| u.cpu_cores).sum::<usize>();
        let total_memory = active.values().map(|u| u.memory_mb).sum::<usize>();
        let active_task_count = active.len();

        ResourceUsage {
            used_cpu_cores: total_cpu,
            available_cpu_cores: self.cpu_semaphore.available_permits(),
            used_memory_mb: total_memory,
            available_memory_mb: self.memory_semaphore.available_permits(),
            active_tasks: active_task_count,
        }
    }
}

/// Resource usage information
#[derive(Debug, Clone)]
pub struct ResourceUsage {
    pub used_cpu_cores: usize,
    pub available_cpu_cores: usize,
    pub used_memory_mb: usize,
    pub available_memory_mb: usize,
    pub active_tasks: usize,
}

/// Resource-aware spawner errors
#[derive(Debug, thiserror::Error)]
pub enum ResourceAwareSpawnerError {
    #[error("Resource limit exceeded")]
    ResourceLimitExceeded,
}

/// Create a default task scheduler optimized for enterprise workloads
pub fn create_enterprise_scheduler() -> TaskScheduler {
    TaskScheduler::new(50, 1000) // 50 concurrent tasks, 1000 queue size
}

/// Create a resource-aware spawner for enterprise deployments
pub fn create_enterprise_spawner() -> ResourceAwareSpawner {
    ResourceAwareSpawner::new(16, 8192) // 16 CPU cores, 8GB memory
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;

    use super::*;

    fn quick_task(id: &str, priority: TaskPriority, counter: Arc<AtomicUsize>) -> PrioritizedTask {
        PrioritizedTask::new(
            id.to_string(),
            priority,
            move || {
                let counter = counter.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
            },
            HashMap::new(),
        )
    }

    fn gated_task(id: &str, gate: Arc<Notify>, counter: Arc<AtomicUsize>) -> PrioritizedTask {
        PrioritizedTask::new(
            id.to_string(),
            TaskPriority::Normal,
            move || {
                let gate = gate.clone();
                let counter = counter.clone();
                async move {
                    gate.notified().await;
                    counter.fetch_add(1, Ordering::SeqCst);
                }
            },
            HashMap::new(),
        )
    }

    async fn yield_until<F: Fn() -> bool>(cond: F) {
        for _ in 0..10_000 {
            if cond() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("condition never became true");
    }

    #[test]
    fn priorities_order_critical_first() {
        assert!(TaskPriority::Critical < TaskPriority::High);
        assert!(TaskPriority::High < TaskPriority::Normal);
        assert!(TaskPriority::Normal < TaskPriority::Low);
    }

    #[test]
    fn prioritized_task_records_metadata() {
        let mut meta = HashMap::new();
        meta.insert("k".to_string(), "v".to_string());
        let t = PrioritizedTask::new("id".into(), TaskPriority::High, || async {}, meta);
        assert_eq!(t.id, "id");
        assert_eq!(t.priority, TaskPriority::High);
        assert_eq!(t.metadata["k"], "v");
    }

    #[tokio::test]
    async fn scheduled_task_runs_and_can_be_awaited() {
        let s = TaskScheduler::new(2, 10);
        let gate = Arc::new(Notify::new());
        let ran = Arc::new(AtomicUsize::new(0));
        let id = s
            .schedule_task(gated_task("t1", gate.clone(), ran.clone()))
            .await
            .unwrap();
        assert_eq!(id, "t1");
        let stats = s.stats().await;
        assert_eq!((stats.active_tasks, stats.queued_tasks), (1, 0));
        assert_eq!(stats.available_permits, 1);
        gate.notify_one();
        s.wait_for_task("t1").await.unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        yield_until(|| s.concurrency_limit.available_permits() == 2).await;
    }

    #[tokio::test]
    async fn waiting_for_unknown_task_fails() {
        let s = TaskScheduler::new(1, 1);
        assert!(matches!(
            s.wait_for_task("nope").await,
            Err(TaskSchedulerError::TaskNotFound)
        ));
    }

    #[tokio::test]
    async fn full_queue_rejects_new_tasks() {
        let s = TaskScheduler::new(1, 0);
        let err = s
            .schedule_task(quick_task("a", TaskPriority::Low, Arc::default()))
            .await
            .unwrap_err();
        assert!(matches!(err, TaskSchedulerError::QueueFull));
        assert_eq!(err.to_string(), "Task queue is full");
    }

    #[tokio::test]
    async fn cancel_aborts_running_task_and_frees_permit() {
        let s = TaskScheduler::new(1, 10);
        let ran = Arc::new(AtomicUsize::new(0));
        s.schedule_task(gated_task("run", Arc::new(Notify::new()), ran.clone()))
            .await
            .unwrap();
        assert_eq!(s.stats().await.available_permits, 0);
        assert!(s.cancel_task("run").await.unwrap());
        yield_until(|| s.concurrency_limit.available_permits() == 1).await;
        assert_eq!(ran.load(Ordering::SeqCst), 0);
        assert!(matches!(
            s.cancel_task("run").await,
            Err(TaskSchedulerError::TaskNotFound)
        ));
    }

    #[tokio::test]
    async fn cancel_removes_queued_task() {
        let s = Arc::new(TaskScheduler::new(1, 10));
        let gate = Arc::new(Notify::new());
        let ran = Arc::new(AtomicUsize::new(0));
        s.schedule_task(gated_task("first", gate.clone(), ran.clone()))
            .await
            .unwrap();

        let (scheduled, ()) = tokio::join!(
            s.schedule_task(quick_task("second", TaskPriority::High, ran.clone())),
            async {
                yield_until(|| {
                    s.task_queue
                        .try_lock()
                        .map(|q| q.values().map(|v| v.len()).sum::<usize>() == 1)
                        .unwrap_or(false)
                })
                .await;
                assert!(s.cancel_task("second").await.unwrap());
                gate.notify_one();
            }
        );
        assert_eq!(scheduled.unwrap(), "second");
        s.wait_for_task("first").await.ok();
        assert_eq!(s.stats().await.queued_tasks, 0);
        assert_eq!(ran.load(Ordering::SeqCst), 1, "cancelled task must not run");
    }

    #[tokio::test]
    async fn waiting_for_a_queued_task_returns_once_it_has_run() {
        let s = Arc::new(TaskScheduler::new(1, 10));
        let first_gate = Arc::new(Notify::new());
        let second_gate = Arc::new(Notify::new());
        let ran = Arc::new(AtomicUsize::new(0));
        s.schedule_task(gated_task("first", first_gate.clone(), ran.clone()))
            .await
            .unwrap();

        // The second task is still running when the waiter takes its handle, so the waiter must not hold active_tasks
        // while awaiting it: the task needs that lock to remove itself. Before the fix this hung until the timeout.
        let outcome = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                s.schedule_task(gated_task("second", second_gate.clone(), ran.clone())),
                async {
                    yield_until(|| {
                        s.task_queue
                            .try_lock()
                            .map(|q| q.values().map(|v| v.len()).sum::<usize>() == 1)
                            .unwrap_or(false)
                    })
                    .await;
                    let (waited, ()) = tokio::join!(s.wait_for_task("second"), async {
                        first_gate.notify_one();
                        // Long enough for the dispatcher to start the second task and the waiter to take its handle.
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        second_gate.notify_one();
                    });
                    waited
                }
            )
        })
        .await;
        let (scheduled, waited) = outcome.expect("wait_for_task on a queued task must return");
        assert_eq!(scheduled.unwrap(), "second");
        waited.unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn shutdown_waits_for_active_tasks() {
        let s = TaskScheduler::new(2, 10);
        let gate = Arc::new(Notify::new());
        let ran = Arc::new(AtomicUsize::new(0));
        s.schedule_task(gated_task("a", gate.clone(), ran.clone()))
            .await
            .unwrap();
        gate.notify_one();
        s.shutdown().await.unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        let stats = s.stats().await;
        assert_eq!((stats.active_tasks, stats.queued_tasks), (0, 0));
    }

    #[tokio::test]
    async fn pipeline_processes_in_order() {
        let p = AsyncPipeline::new(2).add_stage(|n: u32| async move { n * 10 });
        assert_eq!(
            p.process_batch(vec![1, 2, 3]).await.unwrap(),
            vec![10, 20, 30]
        );
        assert!(p.process_batch(vec![]).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pipeline_without_stage_errors() {
        let p: AsyncPipeline<u32, u32> = AsyncPipeline::new(1);
        let err = p.process_batch(vec![1]).await.unwrap_err();
        assert!(matches!(err, AsyncPipelineError::NoProcessors));
        assert_eq!(err.to_string(), "No processors configured in pipeline");
        assert!(p.process_batch(vec![]).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pipeline_reports_panicking_stage() {
        let p = AsyncPipeline::new(1).add_stage(|_: u32| async move {
            if true {
                panic!("stage failure");
            }
            0u32
        });
        let err = p.process_batch(vec![1]).await.unwrap_err();
        assert!(matches!(err, AsyncPipelineError::TaskPanic));
    }

    #[tokio::test]
    async fn spawner_tracks_and_releases_resources() {
        let sp = ResourceAwareSpawner::new(4, 100);
        let gate = Arc::new(Notify::new());
        let g = gate.clone();
        let handle = sp
            .spawn_task("job".into(), 2, 30, move || async move {
                g.notified().await;
            })
            .await
            .unwrap();
        let u = sp.current_usage().await;
        assert_eq!(
            (
                u.used_cpu_cores,
                u.available_cpu_cores,
                u.used_memory_mb,
                u.available_memory_mb,
                u.active_tasks
            ),
            (2, 2, 30, 70, 1)
        );
        gate.notify_one();
        handle.await.unwrap();
        let u = sp.current_usage().await;
        assert_eq!(
            (
                u.used_cpu_cores,
                u.available_cpu_cores,
                u.used_memory_mb,
                u.available_memory_mb,
                u.active_tasks
            ),
            (0, 4, 0, 100, 0)
        );
    }

    #[tokio::test]
    async fn spawner_allows_zero_resource_tasks() {
        let sp = ResourceAwareSpawner::new(1, 1);
        let ran = Arc::new(AtomicUsize::new(0));
        let r = ran.clone();
        sp.spawn_task("free".into(), 0, 0, move || async move {
            r.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .unwrap()
        .await
        .unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        assert_eq!(sp.current_usage().await.available_cpu_cores, 1);
    }

    #[tokio::test]
    async fn enterprise_factories_use_documented_limits() {
        let s = create_enterprise_scheduler();
        assert_eq!(s.stats().await.available_permits, 50);
        let u = create_enterprise_spawner().current_usage().await;
        assert_eq!((u.available_cpu_cores, u.available_memory_mb), (16, 8192));
        assert_eq!(
            ResourceAwareSpawnerError::ResourceLimitExceeded.to_string(),
            "Resource limit exceeded"
        );
    }
}

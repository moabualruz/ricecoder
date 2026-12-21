//! Activity logger implementation

use std::{collections::HashMap, sync::Arc};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

use crate::{
    error::{ActivityLogError, ActivityLogResult},
    events::{ActivityEvent, EventFilter, LogLevel},
};

/// Logger configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggerConfig {
    /// Minimum log level to process
    pub min_level: LogLevel,
    /// Whether to enable console output
    pub console_output: bool,
    /// Whether to enable file output
    pub file_output: bool,
    /// File output path (if file_output is true)
    pub file_path: Option<String>,
    /// Maximum file size in MB
    pub max_file_size_mb: u64,
    /// Whether to enable structured JSON output
    pub json_format: bool,
    /// Whether to include timestamps
    pub include_timestamps: bool,
    /// Custom fields to include in all logs
    pub custom_fields: HashMap<String, serde_json::Value>,
}

impl Default for LoggerConfig {
    fn default() -> Self {
        Self {
            min_level: LogLevel::Info,
            console_output: true,
            file_output: false,
            file_path: None,
            max_file_size_mb: 100,
            json_format: false,
            include_timestamps: true,
            custom_fields: HashMap::new(),
        }
    }
}

/// Storage backend for activity logs
#[async_trait]
pub trait LogStorage: Send + Sync {
    /// Store an activity event
    async fn store_event(&self, event: &ActivityEvent) -> ActivityLogResult<()>;

    /// Retrieve events matching a filter
    async fn retrieve_events(&self, filter: &EventFilter) -> ActivityLogResult<Vec<ActivityEvent>>;

    /// Get event count matching a filter
    async fn count_events(&self, filter: &EventFilter) -> ActivityLogResult<u64>;

    /// Delete events matching a filter
    async fn delete_events(&self, filter: &EventFilter) -> ActivityLogResult<u64>;

    /// Perform maintenance operations (cleanup, archiving, etc.)
    async fn maintenance(&self) -> ActivityLogResult<()>;
}

/// In-memory storage implementation for testing and development
pub struct MemoryStorage {
    events: RwLock<Vec<ActivityEvent>>,
    max_events: usize,
}

impl MemoryStorage {
    /// Create a new memory storage with max capacity
    pub fn new(max_events: usize) -> Self {
        Self {
            events: RwLock::new(Vec::new()),
            max_events,
        }
    }
}

#[async_trait]
impl LogStorage for MemoryStorage {
    async fn store_event(&self, event: &ActivityEvent) -> ActivityLogResult<()> {
        let mut events = self.events.write().await;

        // Add new event
        events.push(event.clone());

        // Maintain max capacity (remove oldest)
        if events.len() > self.max_events {
            let excess = events.len() - self.max_events;
            events.drain(0..excess);
        }

        Ok(())
    }

    async fn retrieve_events(&self, filter: &EventFilter) -> ActivityLogResult<Vec<ActivityEvent>> {
        let events = self.events.read().await;
        let mut filtered: Vec<_> = events
            .iter()
            .filter(|event| filter.matches(event))
            .cloned()
            .collect();

        // Sort by timestamp (newest first)
        filtered.sort_by_key(|a| std::cmp::Reverse(a.timestamp));

        // Apply limit
        if let Some(limit) = filter.limit {
            filtered.truncate(limit);
        }

        Ok(filtered)
    }

    async fn count_events(&self, filter: &EventFilter) -> ActivityLogResult<u64> {
        let events = self.events.read().await;
        let count = events.iter().filter(|event| filter.matches(event)).count() as u64;
        Ok(count)
    }

    async fn delete_events(&self, filter: &EventFilter) -> ActivityLogResult<u64> {
        let mut events = self.events.write().await;
        let initial_len = events.len();

        events.retain(|event| !filter.matches(event));

        let deleted = (initial_len - events.len()) as u64;
        Ok(deleted)
    }

    async fn maintenance(&self) -> ActivityLogResult<()> {
        // Memory storage doesn't need maintenance
        Ok(())
    }
}

/// Main activity logger
pub struct ActivityLogger {
    config: LoggerConfig,
    storage: Arc<dyn LogStorage>,
    file_lock: tokio::sync::Mutex<()>,
}

impl ActivityLogger {
    /// Create a new activity logger with default configuration
    pub fn new() -> Self {
        Self::with_config(LoggerConfig::default())
    }

    /// Create a new activity logger with custom configuration
    pub fn with_config(config: LoggerConfig) -> Self {
        Self::with_storage(config, Arc::new(MemoryStorage::new(10000)))
    }

    /// Create a new activity logger with custom storage
    pub fn with_storage(config: LoggerConfig, storage: Arc<dyn LogStorage>) -> Self {
        Self {
            config,
            storage,
            file_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Log an activity event
    pub async fn log_activity(&self, event: ActivityEvent) -> ActivityLogResult<()> {
        // Validate the event
        event.validate()?;

        // Check if we should log this level
        if !event.should_log(self.config.min_level) {
            return Ok(());
        }

        // Store the event
        self.storage.store_event(&event).await?;

        // Output to configured destinations
        self.output_event(&event).await?;

        Ok(())
    }

    /// Log a simple activity with basic information
    pub async fn log_simple(
        &self,
        level: LogLevel,
        category: crate::events::EventCategory,
        action: String,
        actor: String,
        resource: String,
    ) -> ActivityLogResult<()> {
        let event = ActivityEvent::new(level, category, action, actor, resource);
        self.log_activity(event).await
    }

    /// Log with additional details
    pub async fn log_with_details(
        &self,
        level: LogLevel,
        category: crate::events::EventCategory,
        action: String,
        actor: String,
        resource: String,
        details: serde_json::Value,
    ) -> ActivityLogResult<()> {
        let event =
            ActivityEvent::new(level, category, action, actor, resource).with_details(details);
        self.log_activity(event).await
    }

    /// Query events matching a filter
    pub async fn query_events(
        &self,
        filter: &EventFilter,
    ) -> ActivityLogResult<Vec<ActivityEvent>> {
        self.storage.retrieve_events(filter).await
    }

    /// Get event count matching a filter
    pub async fn count_events(&self, filter: &EventFilter) -> ActivityLogResult<u64> {
        self.storage.count_events(filter).await
    }

    /// Delete events matching a filter
    pub async fn delete_events(&self, filter: &EventFilter) -> ActivityLogResult<u64> {
        self.storage.delete_events(filter).await
    }

    /// Perform maintenance operations
    pub async fn maintenance(&self) -> ActivityLogResult<()> {
        self.storage.maintenance().await
    }

    /// Get logger statistics
    pub async fn get_stats(&self) -> ActivityLogResult<LoggerStats> {
        let total_events = self
            .storage
            .count_events(&EventFilter::new().with_limit(usize::MAX))
            .await?;
        let recent_events = self
            .storage
            .retrieve_events(&EventFilter::new().with_limit(100))
            .await?;

        let mut level_counts = HashMap::new();
        let mut category_counts = HashMap::new();

        for event in &recent_events {
            *level_counts.entry(event.level).or_insert(0u64) += 1;
            *category_counts
                .entry(event.category.clone())
                .or_insert(0u64) += 1;
        }

        Ok(LoggerStats {
            total_events,
            level_counts,
            category_counts,
        })
    }

    /// Output event to configured destinations
    async fn output_event(&self, event: &ActivityEvent) -> ActivityLogResult<()> {
        // Console output
        if self.config.console_output {
            self.output_to_console(event);
        }

        if self.config.file_output {
            self.output_to_file(event).await?;
        }

        Ok(())
    }

    /// Format an event as a single output line
    fn format_event(&self, event: &ActivityEvent) -> String {
        if self.config.json_format {
            serde_json::to_string(event).unwrap_or_else(|_| "Failed to serialize event".to_string())
        } else {
            event.description()
        }
    }

    /// Append the event to the configured log file, rotating it at the size limit
    async fn output_to_file(&self, event: &ActivityEvent) -> ActivityLogResult<()> {
        let path =
            self.config
                .file_path
                .as_deref()
                .ok_or_else(|| ActivityLogError::ConfigError {
                    field: "file_path".to_string(),
                    message: "file_output requires file_path".to_string(),
                })?;
        let path = std::path::Path::new(path);

        let mut line = String::new();
        if self.config.include_timestamps && !self.config.json_format {
            line.push_str(&event.timestamp.to_rfc3339());
            line.push(' ');
        }
        line.push_str(&self.format_event(event));
        line.push('\n');

        let _guard = self.file_lock.lock().await;

        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            tokio::fs::create_dir_all(parent).await?;
        }

        let max_bytes = self.config.max_file_size_mb.saturating_mul(1024 * 1024);
        if max_bytes > 0 {
            if let Ok(metadata) = tokio::fs::metadata(path).await {
                if metadata.len() >= max_bytes {
                    let mut rotated = path.as_os_str().to_owned();
                    rotated.push(".1");
                    tokio::fs::rename(path, rotated).await?;
                }
            }
        }

        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await?;
        tokio::io::AsyncWriteExt::write_all(&mut file, line.as_bytes()).await?;
        tokio::io::AsyncWriteExt::flush(&mut file).await?;
        Ok(())
    }

    /// Output event to console
    fn output_to_console(&self, event: &ActivityEvent) {
        let message = self.format_event(event);

        match event.level {
            LogLevel::Debug => debug!("{}", message),
            LogLevel::Info => info!("{}", message),
            LogLevel::Warn => warn!("{}", message),
            LogLevel::Error | LogLevel::Critical => error!("{}", message),
        }
    }
}

/// Logger statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggerStats {
    /// Total number of events logged
    pub total_events: u64,
    /// Event count by log level
    pub level_counts: HashMap<LogLevel, u64>,
    /// Event count by category
    pub category_counts: HashMap<crate::events::EventCategory, u64>,
}

impl Default for ActivityLogger {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for MemoryStorage {
    fn default() -> Self {
        Self::new(10000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::EventCategory;

    fn file_config(path: &std::path::Path) -> LoggerConfig {
        LoggerConfig {
            console_output: false,
            file_output: true,
            file_path: Some(path.to_string_lossy().into_owned()),
            ..LoggerConfig::default()
        }
    }

    async fn log(logger: &ActivityLogger, action: &str) -> ActivityLogResult<()> {
        logger
            .log_simple(
                LogLevel::Info,
                EventCategory::System,
                action.to_string(),
                "alice".to_string(),
                "res".to_string(),
            )
            .await
    }

    #[tokio::test]
    async fn file_output_appends_text_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("activity.log");
        let logger = ActivityLogger::with_config(file_config(&path));
        log(&logger, "first").await.unwrap();
        log(&logger, "second").await.unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<_> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("first") && lines[1].contains("second"));
    }

    #[tokio::test]
    async fn file_output_writes_json_lines_when_json_format() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.jsonl");
        let config = LoggerConfig {
            json_format: true,
            ..file_config(&path)
        };
        let logger = ActivityLogger::with_config(config);
        log(&logger, "first").await.unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let event: ActivityEvent = serde_json::from_str(content.lines().next().unwrap()).unwrap();
        assert_eq!(event.action, "first");
    }

    #[tokio::test]
    async fn file_output_without_path_is_a_config_error() {
        let config = LoggerConfig {
            console_output: false,
            file_output: true,
            file_path: None,
            ..LoggerConfig::default()
        };
        let logger = ActivityLogger::with_config(config);
        assert!(matches!(
            log(&logger, "x").await,
            Err(ActivityLogError::ConfigError { .. })
        ));
    }

    #[tokio::test]
    async fn file_output_rotates_when_size_limit_reached() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("activity.log");
        let config = LoggerConfig {
            max_file_size_mb: 1,
            ..file_config(&path)
        };
        std::fs::write(&path, vec![b'x'; 1024 * 1024]).unwrap();
        let logger = ActivityLogger::with_config(config);
        log(&logger, "after-rotation").await.unwrap();
        let rotated = dir.path().join("activity.log.1");
        assert_eq!(std::fs::metadata(&rotated).unwrap().len(), 1024 * 1024);
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content.lines().count(), 1);
        assert!(content.contains("after-rotation"));
    }
}

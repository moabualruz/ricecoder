//! Log storage and retention management

use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::{
    error::{ActivityLogError, ActivityLogResult},
    events::{ActivityEvent, EventFilter},
    logger::LogStorage,
};

/// Retention policy for log management
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionPolicy {
    /// Maximum age of logs to keep (in days)
    pub max_age_days: u32,
    /// Maximum number of log entries to keep
    pub max_entries: Option<u64>,
    /// Maximum storage size in bytes
    pub max_size_bytes: Option<u64>,
    /// Categories to retain longer
    pub extended_retention_categories: Vec<crate::events::EventCategory>,
    /// Extended retention period for special categories (in days)
    pub extended_retention_days: u32,
    /// Whether to compress old logs
    pub compress_old_logs: bool,
    /// Archive destination (None means delete)
    pub archive_destination: Option<String>,
}

/// Storage statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageStats {
    /// Total number of events stored
    pub total_events: u64,
    /// Storage size in bytes
    pub storage_size_bytes: u64,
    /// Oldest event timestamp
    pub oldest_event: Option<DateTime<Utc>>,
    /// Newest event timestamp
    pub newest_event: Option<DateTime<Utc>>,
    /// Events by category
    pub events_by_category: HashMap<crate::events::EventCategory, u64>,
    /// Events by level
    pub events_by_level: HashMap<crate::events::LogLevel, u64>,
    /// Last maintenance run
    pub last_maintenance: Option<DateTime<Utc>>,
}

/// File-based log storage implementation
pub struct FileStorage {
    base_path: std::path::PathBuf,
    retention_policy: RetentionPolicy,
    stats: std::sync::Mutex<StorageStats>,
    io_lock: tokio::sync::Mutex<()>,
}

impl FileStorage {
    /// Create a new file storage
    pub fn new(
        base_path: std::path::PathBuf,
        retention_policy: RetentionPolicy,
    ) -> ActivityLogResult<Self> {
        std::fs::create_dir_all(&base_path)?;

        let stats = StorageStats {
            total_events: 0,
            storage_size_bytes: 0,
            oldest_event: None,
            newest_event: None,
            events_by_category: HashMap::new(),
            events_by_level: HashMap::new(),
            last_maintenance: None,
        };

        Ok(Self {
            base_path,
            retention_policy,
            stats: std::sync::Mutex::new(stats),
            io_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Get file path for a date
    fn get_file_path(&self, date: &DateTime<Utc>) -> std::path::PathBuf {
        let date_str = date.format("%Y-%m-%d").to_string();
        self.base_path.join(format!("activity-{}.log", date_str))
    }

    /// List activity log files in the storage directory with the date in their name
    fn log_files(&self) -> ActivityLogResult<Vec<(std::path::PathBuf, chrono::NaiveDate)>> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&self.base_path)?.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(date_str) = name
                .strip_prefix("activity-")
                .and_then(|n| n.strip_suffix(".log"))
            else {
                continue;
            };
            if let Ok(date) = chrono::NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
                files.push((entry.path(), date));
            }
        }
        files.sort();
        Ok(files)
    }

    /// Rewrite a log file keeping only events for which `keep` returns true.
    ///
    /// Lines that are not valid events are preserved. The file is replaced
    /// atomically, or deleted when nothing remains. Returns the removed events.
    async fn rewrite_file(
        path: &std::path::Path,
        keep: impl Fn(&ActivityEvent) -> bool,
    ) -> ActivityLogResult<Vec<ActivityEvent>> {
        let content = tokio::fs::read_to_string(path).await?;
        let mut kept = String::new();
        let mut removed = Vec::new();
        for line in content.lines() {
            match serde_json::from_str::<ActivityEvent>(line) {
                Ok(event) if !keep(&event) => removed.push(event),
                _ => {
                    kept.push_str(line);
                    kept.push('\n');
                }
            }
        }
        if removed.is_empty() {
            return Ok(removed);
        }
        if kept.trim().is_empty() {
            tokio::fs::remove_file(path).await?;
        } else {
            let tmp = path.with_extension("log.tmp");
            tokio::fs::write(&tmp, kept).await?;
            tokio::fs::rename(&tmp, path).await?;
        }
        Ok(removed)
    }

    /// Update storage statistics
    fn update_stats(&self, event: &ActivityEvent, added: bool) {
        let mut stats = self.stats.lock().unwrap();

        if added {
            stats.total_events += 1;
            *stats
                .events_by_category
                .entry(event.category.clone())
                .or_insert(0) += 1;
            *stats.events_by_level.entry(event.level).or_insert(0) += 1;

            // Update timestamps
            if stats.oldest_event.is_none() || event.timestamp < stats.oldest_event.unwrap() {
                stats.oldest_event = Some(event.timestamp);
            }
            if stats.newest_event.is_none() || event.timestamp > stats.newest_event.unwrap() {
                stats.newest_event = Some(event.timestamp);
            }

            // Estimate storage size (rough calculation)
            stats.storage_size_bytes += serde_json::to_string(event)
                .map(|s| s.len() as u64)
                .unwrap_or(100);
        } else {
            stats.total_events = stats.total_events.saturating_sub(1);
            if let Some(count) = stats.events_by_category.get_mut(&event.category) {
                *count = count.saturating_sub(1);
            }
            if let Some(count) = stats.events_by_level.get_mut(&event.level) {
                *count = count.saturating_sub(1);
            }
        }
    }
}

#[async_trait]
impl LogStorage for FileStorage {
    async fn store_event(&self, event: &ActivityEvent) -> ActivityLogResult<()> {
        let file_path = self.get_file_path(&event.timestamp);

        // Serialize event
        let json_line = serde_json::to_string(event)? + "\n";
        let _guard = self.io_lock.lock().await;

        // Append to file
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file_path)
            .await?;
        file.write_all(json_line.as_bytes()).await?;
        file.flush().await?;

        self.update_stats(event, true);
        Ok(())
    }

    async fn retrieve_events(&self, filter: &EventFilter) -> ActivityLogResult<Vec<ActivityEvent>> {
        let mut results = Vec::new();

        // For simplicity, read recent files (last 7 days)
        for i in 0..7 {
            let date = Utc::now() - Duration::days(i);
            let file_path = self.get_file_path(&date);

            if file_path.exists() {
                let content = tokio::fs::read_to_string(&file_path).await?;
                for line in content.lines() {
                    if let Ok(event) = serde_json::from_str::<ActivityEvent>(line) {
                        if filter.matches(&event) {
                            results.push(event);
                            if let Some(limit) = filter.limit {
                                if results.len() >= limit {
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Sort by timestamp (newest first)
        results.sort_by_key(|a| std::cmp::Reverse(a.timestamp));

        Ok(results)
    }

    async fn count_events(&self, filter: &EventFilter) -> ActivityLogResult<u64> {
        // Simplified implementation - in practice, you'd use indexes
        let events = self.retrieve_events(filter).await?;
        Ok(events.len() as u64)
    }

    async fn delete_events(&self, filter: &EventFilter) -> ActivityLogResult<u64> {
        let _guard = self.io_lock.lock().await;
        let mut deleted = 0u64;
        for (path, _) in self.log_files()? {
            let removed = Self::rewrite_file(&path, |event| !filter.matches(event)).await?;
            deleted += removed.len() as u64;
            for event in &removed {
                self.update_stats(event, false);
            }
        }
        Ok(deleted)
    }

    async fn maintenance(&self) -> ActivityLogResult<()> {
        let _guard = self.io_lock.lock().await;
        let now = Utc::now();
        let cutoff = (now - Duration::days(self.retention_policy.max_age_days as i64)).date_naive();
        let extended_cutoff = (now
            - Duration::days(
                self.retention_policy
                    .extended_retention_days
                    .max(self.retention_policy.max_age_days) as i64,
            ))
        .date_naive();
        let extended = &self.retention_policy.extended_retention_categories;

        let mut removed_events = 0u64;
        let mut removed_files = 0u64;
        for (path, date) in self.log_files()? {
            if date >= cutoff {
                continue;
            }
            let removed = if date < extended_cutoff {
                Self::rewrite_file(&path, |_| false).await?
            } else {
                Self::rewrite_file(&path, |event| extended.contains(&event.category)).await?
            };
            removed_events += removed.len() as u64;
            if !path.exists() {
                removed_files += 1;
            }
            for event in &removed {
                self.update_stats(event, false);
            }
        }

        self.stats.lock().unwrap().last_maintenance = Some(now);

        tracing::info!(
            "Maintenance completed: {} files removed, {} events expired",
            removed_files,
            removed_events
        );
        Ok(())
    }
}

/// Database-backed log storage (placeholder for future implementation)
pub struct DatabaseStorage {
    connection_string: String,
    retention_policy: RetentionPolicy,
}

impl DatabaseStorage {
    /// Create a new database storage
    pub fn new(connection_string: String, retention_policy: RetentionPolicy) -> Self {
        Self {
            connection_string,
            retention_policy,
        }
    }

    /// Connection string this storage was configured with
    pub fn connection_string(&self) -> &str {
        &self.connection_string
    }

    /// Retention policy this storage was configured with
    pub fn retention_policy(&self) -> &RetentionPolicy {
        &self.retention_policy
    }
}

#[async_trait]
impl LogStorage for DatabaseStorage {
    async fn store_event(&self, _event: &ActivityEvent) -> ActivityLogResult<()> {
        // Placeholder - would implement database storage
        Err(ActivityLogError::StorageError {
            message: "Database storage not yet implemented".to_string(),
        })
    }

    async fn retrieve_events(
        &self,
        _filter: &EventFilter,
    ) -> ActivityLogResult<Vec<ActivityEvent>> {
        // Placeholder - would implement database queries
        Err(ActivityLogError::StorageError {
            message: "Database storage not yet implemented".to_string(),
        })
    }

    async fn count_events(&self, _filter: &EventFilter) -> ActivityLogResult<u64> {
        // Placeholder
        Ok(0)
    }

    async fn delete_events(&self, _filter: &EventFilter) -> ActivityLogResult<u64> {
        // Placeholder
        Ok(0)
    }

    async fn maintenance(&self) -> ActivityLogResult<()> {
        // Placeholder - would implement database cleanup
        Ok(())
    }
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            max_age_days: 90,                        // 90 days
            max_entries: Some(100000),               // 100k entries
            max_size_bytes: Some(100 * 1024 * 1024), // 100MB
            extended_retention_categories: vec![
                crate::events::EventCategory::Security,
                crate::events::EventCategory::Security,
            ],
            extended_retention_days: 365, // 1 year for security/compliance
            compress_old_logs: true,
            archive_destination: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::events::{EventCategory, LogLevel};

    fn event_at(timestamp: DateTime<Utc>, category: EventCategory, actor: &str) -> ActivityEvent {
        let mut event = ActivityEvent::new(
            LogLevel::Info,
            category,
            "act".to_string(),
            actor.to_string(),
            "res".to_string(),
        );
        event.timestamp = timestamp;
        event
    }

    fn policy(max_age_days: u32, extended_days: u32) -> RetentionPolicy {
        RetentionPolicy {
            max_age_days,
            extended_retention_categories: vec![EventCategory::Security],
            extended_retention_days: extended_days,
            ..RetentionPolicy::default()
        }
    }

    fn log_files(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn delete_events_removes_matching_events_and_reports_count() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FileStorage::new(dir.path().to_path_buf(), policy(30, 365)).unwrap();
        let now = Utc::now();
        storage
            .store_event(&event_at(now, EventCategory::System, "alice"))
            .await
            .unwrap();
        storage
            .store_event(&event_at(now, EventCategory::System, "alice"))
            .await
            .unwrap();
        storage
            .store_event(&event_at(now, EventCategory::System, "bob"))
            .await
            .unwrap();
        // Older than the 7 day retrieval window: delete must still reach it.
        storage
            .store_event(&event_at(
                now - Duration::days(20),
                EventCategory::System,
                "alice",
            ))
            .await
            .unwrap();

        let filter = EventFilter::new().with_actor("alice".to_string());
        let deleted = storage.delete_events(&filter).await.unwrap();
        assert_eq!(deleted, 3);

        let remaining = storage
            .retrieve_events(&EventFilter::new().with_limit(100))
            .await
            .unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].actor, "bob");
        assert_eq!(storage.stats.lock().unwrap().total_events, 1);
    }

    #[tokio::test]
    async fn delete_events_removes_file_when_it_becomes_empty() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FileStorage::new(dir.path().to_path_buf(), policy(30, 365)).unwrap();
        storage
            .store_event(&event_at(Utc::now(), EventCategory::System, "alice"))
            .await
            .unwrap();
        let deleted = storage.delete_events(&EventFilter::new()).await.unwrap();
        assert_eq!(deleted, 1);
        assert!(log_files(dir.path()).is_empty());
    }

    #[tokio::test]
    async fn maintenance_removes_files_past_retention_only() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FileStorage::new(dir.path().to_path_buf(), policy(30, 365)).unwrap();
        let now = Utc::now();
        let old = now - Duration::days(60);
        storage
            .store_event(&event_at(old, EventCategory::System, "a"))
            .await
            .unwrap();
        storage
            .store_event(&event_at(now, EventCategory::System, "a"))
            .await
            .unwrap();
        std::fs::write(dir.path().join("notes.txt"), "keep").unwrap();

        storage.maintenance().await.unwrap();

        let names = log_files(dir.path());
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"notes.txt".to_string()));
        assert!(!names.contains(&format!("activity-{}.log", old.format("%Y-%m-%d"))));
        assert!(storage.stats.lock().unwrap().last_maintenance.is_some());
    }

    #[tokio::test]
    async fn maintenance_keeps_extended_retention_categories_longer() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FileStorage::new(dir.path().to_path_buf(), policy(30, 365)).unwrap();
        let old = Utc::now() - Duration::days(60);
        storage
            .store_event(&event_at(old, EventCategory::System, "sys"))
            .await
            .unwrap();
        storage
            .store_event(&event_at(old, EventCategory::Security, "sec"))
            .await
            .unwrap();
        let ancient = Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap();
        storage
            .store_event(&event_at(ancient, EventCategory::Security, "sec"))
            .await
            .unwrap();

        storage.maintenance().await.unwrap();

        let content = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .collect::<String>();
        assert!(content.contains("\"sec\""));
        assert!(!content.contains("\"sys\""));
        assert_eq!(log_files(dir.path()).len(), 1);
    }
}

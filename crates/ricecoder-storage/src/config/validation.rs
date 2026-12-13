//! Configuration validation and schema management
//!
//! This module provides JSON Schema validation for configuration files,
//! migration support, and validation error reporting.

use std::collections::HashMap;

use jsonschema::JSONSchema;
use serde_json::Value;

use crate::{
    config::Config,
    error::{StorageError, StorageResult},
};

/// Configuration validation error
#[derive(Debug, Clone)]
pub struct ValidationError {
    pub field: String,
    pub message: String,
    pub value: Option<Value>,
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Validation error at '{}': {}", self.field, self.message)
    }
}

impl std::error::Error for ValidationError {}

/// Configuration validator with schema support
pub struct ConfigValidator {
    schemas: HashMap<String, JSONSchema>,
}

impl ConfigValidator {
    /// Create a new configuration validator
    pub fn new() -> Self {
        Self {
            schemas: HashMap::new(),
        }
    }

    /// Add a JSON schema for validation
    pub fn add_schema(&mut self, name: String, schema: Value) -> StorageResult<()> {
        let compiled_schema =
            JSONSchema::compile(&schema).map_err(|e| StorageError::ConfigValidation {
                errors: vec![format!("Invalid schema '{}': {}", name, e)],
            })?;
        self.schemas.insert(name, compiled_schema);
        Ok(())
    }

    /// Load built-in schemas
    pub fn load_builtin_schemas(&mut self) -> StorageResult<()> {
        // Load provider schema
        let provider_schema = Self::get_provider_schema();
        self.add_schema("providers".to_string(), provider_schema)?;

        // Load defaults schema
        let defaults_schema = Self::get_defaults_schema();
        self.add_schema("defaults".to_string(), defaults_schema)?;

        // Load Governance schema
        let governance_schema = Self::get_governance_schema();
        self.add_schema("Governance".to_string(), governance_schema)?;

        Ok(())
    }

    /// Validate a configuration against all registered schemas
    pub fn validate(&self, config: &Config) -> StorageResult<()> {
        let mut errors = Vec::new();

        // Validate providers configuration
        if let Some(schema) = self.schemas.get("providers") {
            let providers_value = serde_json::to_value(&config.providers).map_err(|e| {
                StorageError::Internal(format!("Failed to serialize providers: {}", e))
            })?;
            if !schema.is_valid(&providers_value) {
                let validation_errors: Vec<String> = schema
                    .validate(&providers_value)
                    .err()
                    .map(|errs| errs.map(|e| e.to_string()).collect())
                    .unwrap_or_default();
                errors.push(format!(
                    "providers validation failed: {}",
                    validation_errors.join(", ")
                ));
            }
        }

        // Validate defaults configuration
        if let Some(schema) = self.schemas.get("defaults") {
            let defaults_value = serde_json::to_value(&config.defaults).map_err(|e| {
                StorageError::Internal(format!("Failed to serialize defaults: {}", e))
            })?;
            if !schema.is_valid(&defaults_value) {
                let validation_errors: Vec<String> = schema
                    .validate(&defaults_value)
                    .err()
                    .map(|errs| errs.map(|e| e.to_string()).collect())
                    .unwrap_or_default();
                errors.push(format!(
                    "defaults validation failed: {}",
                    validation_errors.join(", ")
                ));
            }
        }

        // Validate Governance rules
        if let Some(schema) = self.schemas.get("Governance") {
            let governance_value = serde_json::to_value(&config.Governance).map_err(|e| {
                StorageError::Internal(format!("Failed to serialize Governance: {}", e))
            })?;
            if !schema.is_valid(&governance_value) {
                let validation_errors: Vec<String> = schema
                    .validate(&governance_value)
                    .err()
                    .map(|errs| errs.map(|e| e.to_string()).collect())
                    .unwrap_or_default();
                errors.push(format!(
                    "Governance validation failed: {}",
                    validation_errors.join(", ")
                ));
            }
        }

        if !errors.is_empty() {
            return Err(StorageError::ConfigValidation { errors });
        }

        Ok(())
    }

    /// Get JSON schema for providers configuration
    fn get_provider_schema() -> Value {
        serde_json::json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": {
                "default_provider": {
                    "type": ["string", "null"],
                    "enum": ["openai", "anthropic", "ollama", "google", null]
                },
                "api_keys": {
                    "type": "object",
                    "patternProperties": {
                        ".*": {
                            "type": "string",
                            "minLength": 1,
                            "description": "API key must not be empty"
                        }
                    }
                },
                "endpoints": {
                    "type": "object",
                    "patternProperties": {
                        ".*": {
                            "type": "string",
                            "pattern": "^https?://",
                            "description": "Endpoint must be a valid HTTP/HTTPS URL"
                        }
                    }
                }
            },
            "required": ["api_keys", "endpoints"],
            "additionalProperties": false
        })
    }

    /// Get JSON schema for defaults configuration
    fn get_defaults_schema() -> Value {
        serde_json::json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "properties": {
                "model": {
                    "type": ["string", "null"],
                    "minLength": 1
                },
                "temperature": {
                    "type": ["number", "null"],
                    "minimum": 0.0,
                    "maximum": 2.0
                },
                "max_tokens": {
                    "type": ["integer", "null"],
                    "minimum": 1
                },
                "top_p": {
                    "type": ["number", "null"],
                    "minimum": 0.0,
                    "maximum": 1.0
                },
                "frequency_penalty": {
                    "type": ["number", "null"],
                    "minimum": -2.0,
                    "maximum": 2.0
                },
                "presence_penalty": {
                    "type": ["number", "null"],
                    "minimum": -2.0,
                    "maximum": 2.0
                }
            },
            "additionalProperties": false
        })
    }

    /// Get JSON schema for Governance rules
    fn get_governance_schema() -> Value {
        serde_json::json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Rule name cannot be empty"
                    },
                    "content": {
                        "type": "string",
                        "minLength": 1,
                        "description": "Rule content cannot be empty"
                    },
                    "priority": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": 100
                    },
                    "enabled": {
                        "type": "boolean"
                    },
                    "conditions": {
                        "type": "object",
                        "additionalProperties": true
                    }
                },
                "required": ["name", "content"],
                "additionalProperties": false
            }
        })
    }
}

impl Default for ConfigValidator {
    fn default() -> Self {
        Self::new()
    }
}

/// Configuration migration manager
pub struct ConfigMigrationManager {
    migrations: Vec<Box<dyn ConfigMigration>>,
}

impl ConfigMigrationManager {
    /// Create a new migration manager
    pub fn new() -> Self {
        Self {
            migrations: Vec::new(),
        }
    }

    /// Add a migration
    pub fn add_migration(&mut self, migration: Box<dyn ConfigMigration>) {
        self.migrations.push(migration);
    }

    /// Load built-in migrations
    pub fn load_builtin_migrations(&mut self) {
        // Migration from v1.0 to v1.1: Add new fields with defaults
        self.add_migration(Box::new(V1_0ToV1_1Migration));

        // Migration from v1.1 to v1.2: Rename fields
        self.add_migration(Box::new(V1_1ToV1_2Migration));
    }

    /// Apply all applicable migrations to a configuration
    pub fn migrate(
        &self,
        config: &mut Config,
        from_version: &str,
        to_version: &str,
    ) -> StorageResult<()> {
        for migration in &self.migrations {
            if migration.applies_to(from_version, to_version) {
                migration.migrate(config)?;
                tracing::info!("Applied migration: {}", migration.name());
            }
        }
        Ok(())
    }
}

impl Default for ConfigMigrationManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Trait for configuration migrations
pub trait ConfigMigration {
    /// Name of the migration
    fn name(&self) -> &str;

    /// Check if this migration applies to the version transition
    fn applies_to(&self, from_version: &str, to_version: &str) -> bool;

    /// Apply the migration to the configuration
    fn migrate(&self, config: &mut Config) -> StorageResult<()>;
}

/// Migration from v1.0 to v1.1: Add new fields with defaults
struct V1_0ToV1_1Migration;

impl ConfigMigration for V1_0ToV1_1Migration {
    fn name(&self) -> &str {
        "v1.0 -> v1.1: Add new fields with defaults"
    }

    fn applies_to(&self, from_version: &str, to_version: &str) -> bool {
        from_version == "1.0" && to_version == "1.1"
    }

    fn migrate(&self, config: &mut Config) -> StorageResult<()> {
        // Migration logic for v1.0 to v1.1
        // Since the actual config structure is simpler, we'll just validate
        // that existing values are reasonable

        // Ensure temperature is within valid range
        if let Some(temp) = config.defaults.temperature {
            if !(0.0..=2.0).contains(&temp) {
                config.defaults.temperature = Some(temp.clamp(0.0, 2.0));
            }
        }

        // Ensure max_tokens is reasonable
        if let Some(max_tokens) = config.defaults.max_tokens {
            if max_tokens == 0 {
                config.defaults.max_tokens = Some(4096); // Default reasonable value
            }
        }

        Ok(())
    }
}

/// Migration from v1.1 to v1.2: Rename fields
struct V1_1ToV1_2Migration;

impl ConfigMigration for V1_1ToV1_2Migration {
    fn name(&self) -> &str {
        "v1.1 -> v1.2: Rename deprecated fields"
    }

    fn applies_to(&self, from_version: &str, to_version: &str) -> bool {
        from_version == "1.1" && to_version == "1.2"
    }

    fn migrate(&self, _config: &mut Config) -> StorageResult<()> {
        // Migration logic for v1.1 to v1.2
        // Currently no field renames needed, but this could be extended
        // for future migrations

        Ok(())
    }
}

/// Configuration backup and restore
pub struct ConfigBackupManager {
    backup_dir: std::path::PathBuf,
}

impl ConfigBackupManager {
    /// Create a new backup manager
    pub fn new(backup_dir: std::path::PathBuf) -> Self {
        Self { backup_dir }
    }

    /// Create a backup of the current configuration
    pub async fn create_backup(
        &self,
        config: &Config,
        name: &str,
    ) -> StorageResult<std::path::PathBuf> {
        use tokio::fs;

        // Ensure backup directory exists
        fs::create_dir_all(&self.backup_dir).await?;

        let timestamp = chrono::Utc::now().format("%Y%m%d_%H%M%S");
        let filename = format!("{}_{}.yaml", name, timestamp);
        let backup_path = self.backup_dir.join(filename);

        let yaml_content = serde_yaml::to_string(config)?;
        fs::write(&backup_path, yaml_content).await?;

        tracing::info!("Configuration backup created: {}", backup_path.display());
        Ok(backup_path)
    }

    /// List available backups
    pub async fn list_backups(&self) -> StorageResult<Vec<std::path::PathBuf>> {
        use tokio::fs;

        if !self.backup_dir.exists() {
            return Ok(vec![]);
        }

        let mut backups = vec![];
        let mut entries = fs::read_dir(&self.backup_dir).await?;

        while let Some(entry) = entries.next_entry().await? {
            if entry.file_type().await?.is_file() {
                if let Some(ext) = entry.path().extension() {
                    if ext == "yaml" {
                        backups.push(entry.path());
                    }
                }
            }
        }

        // Sort by modification time (newest first)
        backups.sort_by(|a, b| {
            let a_meta = std::fs::metadata(a).ok();
            let b_meta = std::fs::metadata(b).ok();
            match (a_meta, b_meta) {
                (Some(a), Some(b)) => b
                    .modified()
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
                    .cmp(&a.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH)),
                _ => std::cmp::Ordering::Equal,
            }
        });

        Ok(backups)
    }

    /// Restore configuration from a backup
    pub async fn restore_backup(&self, backup_path: &std::path::Path) -> StorageResult<Config> {
        use tokio::fs;

        if !backup_path.exists() {
            return Err(StorageError::NotFound(format!(
                "Backup file not found: {}",
                backup_path.display()
            )));
        }

        let content = fs::read_to_string(backup_path).await?;
        let config: Config = serde_yaml::from_str(&content)?;

        tracing::info!(
            "Configuration restored from backup: {}",
            backup_path.display()
        );
        Ok(config)
    }

    /// Clean up old backups (keep only the most recent N)
    pub async fn cleanup_old_backups(&self, keep_count: usize) -> StorageResult<()> {
        let backups = self.list_backups().await?;

        if backups.len() <= keep_count {
            return Ok(());
        }

        // Remove excess backups
        for backup in backups.iter().skip(keep_count) {
            if let Err(e) = tokio::fs::remove_file(backup).await {
                tracing::warn!("Failed to remove old backup {}: {}", backup.display(), e);
            }
        }

        tracing::info!(
            "Cleaned up {} old backups, kept {}",
            backups.len().saturating_sub(keep_count),
            keep_count
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::GovernanceRule, types::DocumentFormat};

    fn loaded_validator() -> ConfigValidator {
        let mut v = ConfigValidator::new();
        v.load_builtin_schemas().unwrap();
        v
    }

    fn errors_of(result: StorageResult<()>) -> Vec<String> {
        match result {
            Err(StorageError::ConfigValidation { errors }) => errors,
            other => panic!("expected ConfigValidation error, got {other:?}"),
        }
    }

    #[test]
    fn validation_error_display_and_default_validator() {
        let e = ValidationError {
            field: "defaults.model".to_string(),
            message: "too short".to_string(),
            value: Some(serde_json::json!("")),
        };
        assert_eq!(
            e.to_string(),
            "Validation error at 'defaults.model': too short"
        );
        let v = ConfigValidator::default();
        assert!(v.schemas.is_empty());
    }

    #[test]
    fn add_schema_rejects_invalid_schema() {
        let mut v = ConfigValidator::new();
        let err = v
            .add_schema("bad".to_string(), serde_json::json!({"type": 12}))
            .unwrap_err();
        match err {
            StorageError::ConfigValidation { errors } => {
                assert_eq!(errors.len(), 1);
                assert!(errors[0].contains("Invalid schema 'bad'"));
            }
            other => panic!("unexpected error {other:?}"),
        }
        assert!(v.schemas.is_empty());
    }

    #[test]
    fn builtin_schemas_are_registered() {
        let v = loaded_validator();
        assert_eq!(v.schemas.len(), 3);
        for name in ["providers", "defaults", "Governance"] {
            assert!(v.schemas.contains_key(name), "{name}");
        }
    }

    #[test]
    fn validator_without_schemas_accepts_anything() {
        let mut config = Config::default();
        config.defaults.temperature = Some(99.0);
        assert!(ConfigValidator::new().validate(&config).is_ok());
    }

    #[test]
    fn default_config_is_valid() {
        assert!(loaded_validator().validate(&Config::default()).is_ok());
    }

    #[test]
    fn out_of_range_defaults_are_rejected() {
        let v = loaded_validator();
        let mut config = Config::default();
        config.defaults.temperature = Some(2.5);
        let errors = errors_of(v.validate(&config));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("defaults validation failed:"));

        let mut config = Config::default();
        config.defaults.max_tokens = Some(0);
        let errors = errors_of(v.validate(&config));
        assert!(errors[0].starts_with("defaults validation failed:"));

        let mut config = Config::default();
        config.defaults.model = Some(String::new());
        assert!(errors_of(v.validate(&config))[0].starts_with("defaults validation failed:"));

        let mut config = Config::default();
        config.defaults.temperature = Some(2.0);
        config.defaults.max_tokens = Some(1);
        config.defaults.model = Some("m".to_string());
        assert!(v.validate(&config).is_ok());
    }

    #[test]
    fn provider_constraints_are_enforced() {
        let v = loaded_validator();

        let mut config = Config::default();
        config.providers.default_provider = Some("nonexistent".to_string());
        assert!(errors_of(v.validate(&config))[0].starts_with("providers validation failed:"));

        let mut config = Config::default();
        config.providers.default_provider = Some("anthropic".to_string());
        assert!(v.validate(&config).is_ok());

        let mut config = Config::default();
        config
            .providers
            .endpoints
            .insert("openai".to_string(), "ftp://example.com".to_string());
        assert!(errors_of(v.validate(&config))[0].starts_with("providers validation failed:"));

        let mut config = Config::default();
        config
            .providers
            .endpoints
            .insert("openai".to_string(), "https://api.example.com".to_string());
        config
            .providers
            .api_keys
            .insert("openai".to_string(), String::new());
        assert!(errors_of(v.validate(&config))[0].starts_with("providers validation failed:"));
    }

    #[test]
    fn governance_rules_with_extra_format_field_fail_schema() {
        let v = loaded_validator();
        let mut config = Config::default();
        config.Governance.push(GovernanceRule {
            name: "r".to_string(),
            content: "c".to_string(),
            format: DocumentFormat::Yaml,
        });
        let errors = errors_of(v.validate(&config));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("Governance validation failed:"));
    }

    #[test]
    fn multiple_failures_are_reported_together() {
        let v = loaded_validator();
        let mut config = Config::default();
        config.defaults.temperature = Some(-1.0);
        config.providers.default_provider = Some("bogus".to_string());
        let errors = errors_of(v.validate(&config));
        assert_eq!(errors.len(), 2);
        assert!(errors[0].starts_with("providers"));
        assert!(errors[1].starts_with("defaults"));
    }

    #[test]
    fn migration_manager_applies_only_matching_migrations() {
        let mut manager = ConfigMigrationManager::default();
        manager.load_builtin_migrations();
        assert_eq!(manager.migrations.len(), 2);

        let mut config = Config::default();
        config.defaults.temperature = Some(5.0);
        config.defaults.max_tokens = Some(0);
        manager.migrate(&mut config, "1.1", "1.2").unwrap();
        assert_eq!(config.defaults.temperature, Some(5.0));
        assert_eq!(config.defaults.max_tokens, Some(0));

        manager.migrate(&mut config, "1.0", "1.1").unwrap();
        assert_eq!(config.defaults.temperature, Some(2.0));
        assert_eq!(config.defaults.max_tokens, Some(4096));

        config.defaults.temperature = Some(-3.0);
        manager.migrate(&mut config, "1.0", "1.1").unwrap();
        assert_eq!(config.defaults.temperature, Some(0.0));

        config.defaults.temperature = Some(1.0);
        config.defaults.max_tokens = Some(10);
        manager.migrate(&mut config, "1.0", "1.1").unwrap();
        assert_eq!(config.defaults.temperature, Some(1.0));
        assert_eq!(config.defaults.max_tokens, Some(10));
    }

    #[test]
    fn migration_metadata() {
        assert!(V1_0ToV1_1Migration.name().starts_with("v1.0 -> v1.1"));
        assert!(V1_1ToV1_2Migration.name().starts_with("v1.1 -> v1.2"));
        assert!(V1_0ToV1_1Migration.applies_to("1.0", "1.1"));
        assert!(!V1_0ToV1_1Migration.applies_to("1.1", "1.2"));
        assert!(V1_1ToV1_2Migration.applies_to("1.1", "1.2"));
        assert!(!V1_1ToV1_2Migration.applies_to("1.0", "1.2"));
        let mut config = Config::default();
        let before = config.clone();
        V1_1ToV1_2Migration.migrate(&mut config).unwrap();
        assert_eq!(config, before);
    }

    struct Named(&'static str);
    impl ConfigMigration for Named {
        fn name(&self) -> &str {
            self.0
        }
        fn applies_to(&self, from: &str, _to: &str) -> bool {
            from == "x"
        }
        fn migrate(&self, config: &mut Config) -> StorageResult<()> {
            config.defaults.model = Some(self.0.to_string());
            Ok(())
        }
    }

    #[test]
    fn custom_migration_can_be_added() {
        let mut manager = ConfigMigrationManager::new();
        manager.add_migration(Box::new(Named("custom")));
        let mut config = Config::default();
        manager.migrate(&mut config, "y", "z").unwrap();
        assert!(config.defaults.model.is_none());
        manager.migrate(&mut config, "x", "z").unwrap();
        assert_eq!(config.defaults.model.as_deref(), Some("custom"));
    }

    #[tokio::test]
    async fn backup_roundtrip_list_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let backup_dir = dir.path().join("nested").join("backups");
        let manager = ConfigBackupManager::new(backup_dir.clone());
        assert!(manager.list_backups().await.unwrap().is_empty());

        let mut config = Config::default();
        config.defaults.model = Some("model-a".to_string());
        let path = manager.create_backup(&config, "snap").await.unwrap();
        assert!(path.starts_with(&backup_dir));
        let fname = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(fname.starts_with("snap_") && fname.ends_with(".yaml"));

        let restored = manager.restore_backup(&path).await.unwrap();
        assert_eq!(restored, config);

        std::fs::write(backup_dir.join("ignored.txt"), "x").unwrap();
        for i in 0..3 {
            std::fs::write(backup_dir.join(format!("extra{i}.yaml")), "x").unwrap();
        }
        assert_eq!(manager.list_backups().await.unwrap().len(), 4);

        manager.cleanup_old_backups(10).await.unwrap();
        assert_eq!(manager.list_backups().await.unwrap().len(), 4);

        manager.cleanup_old_backups(1).await.unwrap();
        assert_eq!(manager.list_backups().await.unwrap().len(), 1);
        assert!(backup_dir.join("ignored.txt").exists());
    }

    #[tokio::test]
    async fn restore_missing_backup_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let manager = ConfigBackupManager::new(dir.path().to_path_buf());
        let err = manager
            .restore_backup(&dir.path().join("missing.yaml"))
            .await
            .unwrap_err();
        assert!(matches!(err, StorageError::NotFound(m) if m.contains("Backup file not found")));
    }
}

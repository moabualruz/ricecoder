// Storage integration for custom commands
// Handles loading and saving custom commands to ricecoder-storage

use std::{
    fs,
    path::{Path, PathBuf},
};

use ricecoder_commands::{CommandDefinition, CommandRegistry, ConfigManager};
use ricecoder_storage::PathResolver;

use crate::error::{CliError, CliResult};

/// Custom commands storage manager
pub struct CustomCommandsStorage {
    global_path: PathBuf,
    project_path: Option<PathBuf>,
}

impl CustomCommandsStorage {
    /// Create a new custom commands storage manager
    pub fn new() -> CliResult<Self> {
        let global_path =
            PathResolver::resolve_global_path().map_err(|e| CliError::Internal(e.to_string()))?;

        let project_path = if PathResolver::resolve_project_path().exists() {
            Some(PathResolver::resolve_project_path())
        } else {
            None
        };

        Ok(Self {
            global_path,
            project_path,
        })
    }

    /// Create storage rooted at explicit paths instead of the resolved ones
    pub fn with_paths(global_path: PathBuf, project_path: Option<PathBuf>) -> Self {
        Self {
            global_path,
            project_path,
        }
    }

    /// Get the commands directory path
    fn commands_dir(&self, use_project: bool) -> PathBuf {
        if use_project {
            if let Some(project_path) = &self.project_path {
                return project_path.join("commands");
            }
        }
        self.global_path.join("commands")
    }

    /// Load all custom commands from storage
    pub fn load_all(&self) -> CliResult<CommandRegistry> {
        let mut registry = CommandRegistry::new();

        // Load from global storage first
        let global_commands_dir = self.commands_dir(false);
        if global_commands_dir.exists() {
            self.load_from_directory(&global_commands_dir, &mut registry)?;
        }

        // Load from project storage (overrides global)
        if let Some(project_path) = &self.project_path {
            let project_commands_dir = project_path.join("commands");
            if project_commands_dir.exists() {
                self.load_from_directory(&project_commands_dir, &mut registry)?;
            }
        }

        Ok(registry)
    }

    /// Load commands from a specific directory
    fn load_from_directory(&self, dir: &Path, registry: &mut CommandRegistry) -> CliResult<()> {
        if !dir.is_dir() {
            return Ok(());
        }

        for entry in fs::read_dir(dir).map_err(CliError::Io)? {
            let entry = entry.map_err(CliError::Io)?;
            let path = entry.path();

            if path.is_file() {
                let file_name = match path.file_name() {
                    Some(name) => name.to_string_lossy(),
                    None => {
                        eprintln!("Warning: Could not get file name for path: {:?}", path);
                        continue;
                    }
                };

                // Try to load as JSON or YAML
                if file_name.ends_with(".json")
                    || file_name.ends_with(".yaml")
                    || file_name.ends_with(".yml")
                {
                    match ConfigManager::load_from_file(&path) {
                        Ok(loaded_registry) => {
                            // Merge loaded commands into registry
                            for cmd in loaded_registry.list_all() {
                                // Ignore duplicates (project overrides global)
                                let _ = registry.register(cmd);
                            }
                        }
                        Err(e) => {
                            // Log warning but continue loading other files
                            eprintln!(
                                "Warning: Failed to load commands from {}: {}",
                                path.display(),
                                e
                            );
                        }
                    }
                }
            }
        }

        Ok(())
    }

    /// Save a command to storage
    pub fn save_command(&self, cmd: &CommandDefinition) -> CliResult<PathBuf> {
        // Determine target directory (prefer project if available)
        let use_project = self.project_path.is_some();
        let target_dir = self.commands_dir(use_project);

        // Create directory if it doesn't exist
        fs::create_dir_all(&target_dir).map_err(CliError::Io)?;

        // Save as JSON with commands wrapper
        let file_name = format!("{}.json", cmd.id);
        let file_path = target_dir.join(&file_name);

        // Create a wrapper with commands array
        let config = serde_json::json!({
            "commands": [cmd]
        });

        // Serialize to JSON
        let json_str =
            serde_json::to_string_pretty(&config).map_err(|e| CliError::Internal(e.to_string()))?;

        // Write file
        fs::write(&file_path, json_str).map_err(CliError::Io)?;

        Ok(file_path)
    }

    /// Delete a command from storage
    pub fn delete_command(&self, command_id: &str) -> CliResult<()> {
        // Try project storage first
        if let Some(project_path) = &self.project_path {
            let project_commands_dir = project_path.join("commands");
            let file_path = project_commands_dir.join(format!("{}.json", command_id));
            if file_path.exists() {
                fs::remove_file(&file_path).map_err(CliError::Io)?;
                return Ok(());
            }
        }

        // Try global storage
        let global_commands_dir = self.commands_dir(false);
        let file_path = global_commands_dir.join(format!("{}.json", command_id));
        if file_path.exists() {
            fs::remove_file(&file_path).map_err(CliError::Io)?;
            return Ok(());
        }

        Err(CliError::InvalidArgument {
            message: format!("Command '{}' not found in storage", command_id),
        })
    }

    /// Get the global storage path
    pub fn global_path(&self) -> &PathBuf {
        &self.global_path
    }

    /// Get the project storage path if available
    pub fn project_path(&self) -> Option<&PathBuf> {
        self.project_path.as_ref()
    }
}

impl Default for CustomCommandsStorage {
    fn default() -> Self {
        Self::new().unwrap_or_else(|_| {
            // Fallback if storage initialization fails
            Self {
                global_path: PathBuf::from("."),
                project_path: None,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn cmd(id: &str) -> CommandDefinition {
        CommandDefinition::new(id, id, "echo hi").with_description("desc")
    }

    fn storage(global: &TempDir, project: Option<&TempDir>) -> CustomCommandsStorage {
        CustomCommandsStorage::with_paths(
            global.path().to_path_buf(),
            project.map(|p| p.path().to_path_buf()),
        )
    }

    #[test]
    fn accessors_return_configured_paths() {
        let g = TempDir::new().unwrap();
        let p = TempDir::new().unwrap();
        let s = storage(&g, Some(&p));
        assert_eq!(s.global_path(), g.path());
        assert_eq!(s.project_path().unwrap(), p.path());
        assert!(storage(&g, None).project_path().is_none());
    }

    #[test]
    fn save_goes_to_project_when_present_else_global() {
        let g = TempDir::new().unwrap();
        let p = TempDir::new().unwrap();
        let path = storage(&g, Some(&p)).save_command(&cmd("a")).unwrap();
        assert_eq!(path, p.path().join("commands/a.json"));
        assert!(path.is_file());

        let path = storage(&g, None).save_command(&cmd("b")).unwrap();
        assert_eq!(path, g.path().join("commands/b.json"));
        let body: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(body["commands"][0]["id"], "b");
    }

    #[test]
    fn load_all_round_trips_and_project_wins_dedup() {
        let g = TempDir::new().unwrap();
        let p = TempDir::new().unwrap();
        let s = storage(&g, Some(&p));
        storage(&g, None).save_command(&cmd("glob")).unwrap();
        s.save_command(&cmd("proj")).unwrap();
        let reg = s.load_all().unwrap();
        let mut ids: Vec<_> = reg.list_all().into_iter().map(|c| c.id).collect();
        ids.sort();
        assert_eq!(ids, vec!["glob", "proj"]);
    }

    #[test]
    fn load_skips_unparsable_and_unrelated_files() {
        let g = TempDir::new().unwrap();
        let dir = g.path().join("commands");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("broken.json"), "{nope").unwrap();
        std::fs::write(dir.join("notes.txt"), "ignore").unwrap();
        std::fs::create_dir(dir.join("sub.json")).unwrap();
        let s = storage(&g, None);
        s.save_command(&cmd("ok")).unwrap();
        let reg = s.load_all().unwrap();
        assert_eq!(reg.list_all().len(), 1);
    }

    #[test]
    fn load_all_without_directories_is_empty() {
        let g = TempDir::new().unwrap();
        assert!(storage(&g, None).load_all().unwrap().list_all().is_empty());
    }

    #[test]
    fn delete_prefers_project_then_global_then_errors() {
        let g = TempDir::new().unwrap();
        let p = TempDir::new().unwrap();
        let s = storage(&g, Some(&p));
        let gpath = storage(&g, None).save_command(&cmd("x")).unwrap();
        let ppath = s.save_command(&cmd("x")).unwrap();
        s.delete_command("x").unwrap();
        assert!(!ppath.exists() && gpath.exists());
        s.delete_command("x").unwrap();
        assert!(!gpath.exists());
        let err = s.delete_command("x").unwrap_err();
        assert!(matches!(err, CliError::InvalidArgument { .. }));
        assert!(err.to_string().contains("'x' not found"));
    }
}

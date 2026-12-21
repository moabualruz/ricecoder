//! TUI command - Launch the terminal user interface

use std::path::PathBuf;


use crate::{
    commands::Command,
    error::{CliError, CliResult},
};

/// TUI command configuration
#[derive(Debug, Clone)]
pub struct TuiConfig {
    /// Theme to use (dark, light, monokai, dracula, nord)
    pub theme: Option<String>,
    /// Enable vim keybindings
    pub vim_mode: bool,
    /// Custom config file path
    pub config_file: Option<PathBuf>,
    /// AI provider to use
    pub provider: Option<String>,
    /// Model to use
    pub model: Option<String>,
}

/// TUI command handler
pub struct TuiCommand {
    theme: Option<String>,
    vim_mode: bool,
    config_file: Option<PathBuf>,
    provider: Option<String>,
    model: Option<String>,
}

impl TuiCommand {
    /// Create a new TUI command
    pub fn new(
        theme: Option<String>,
        vim_mode: bool,
        config_file: Option<PathBuf>,
        provider: Option<String>,
        model: Option<String>,
    ) -> Self {
        Self {
            theme,
            vim_mode,
            config_file,
            provider,
            model,
        }
    }

    /// Get the TUI configuration
    pub fn get_config(&self) -> TuiConfig {
        TuiConfig {
            theme: self.theme.clone(),
            vim_mode: self.vim_mode,
            config_file: self.config_file.clone(),
            provider: self.provider.clone(),
            model: self.model.clone(),
        }
    }
}

#[async_trait::async_trait]
impl Command for TuiCommand {
    async fn execute(&self) -> CliResult<()> {
        // Build TUI configuration
        let config = self.get_config();

        // Launch the TUI application
        launch_tui(config).await
    }
}

/// Launch the TUI application
async fn launch_tui(_config: TuiConfig) -> CliResult<()> {
    use ricecoder_tui::tui::TuiApp;

    // Create and run the TUI application
    let mut app = TuiApp::new()
        .map_err(|e| CliError::Internal(format!("Failed to initialize TUI: {}", e)))?;

    // Run the TUI event loop
    app.run()
        .await
        .map_err(|e| CliError::Internal(format!("TUI error: {}", e)))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_mirrors_constructor_arguments() {
        let cmd = TuiCommand::new(
            Some("nord".into()),
            true,
            Some(PathBuf::from("/tmp/tui.toml")),
            Some("openai".into()),
            Some("gpt".into()),
        );
        let c = cmd.get_config();
        assert_eq!(c.theme.as_deref(), Some("nord"));
        assert!(c.vim_mode);
        assert_eq!(c.config_file, Some(PathBuf::from("/tmp/tui.toml")));
        assert_eq!(c.provider.as_deref(), Some("openai"));
        assert_eq!(c.model.as_deref(), Some("gpt"));
    }

    #[test]
    fn config_defaults_are_empty() {
        let c = TuiCommand::new(None, false, None, None, None).get_config();
        assert!(c.theme.is_none() && !c.vim_mode && c.config_file.is_none());
        assert!(c.provider.is_none() && c.model.is_none());
    }
}

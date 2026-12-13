//! TUI command - Launch the terminal user interface

use std::path::PathBuf;

use async_trait::async_trait;
use chrono;
use ricecoder_providers::provider::manager::ProviderManager;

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

/// Load provider data for TUI initialization
async fn load_provider_data_for_tui(
) -> CliResult<(Vec<ricecoder_tui::model::ProviderInfo>, Option<String>)> {
    // Get provider manager from DI container
    let provider_manager = crate::di::get_service::<ProviderManager>().ok_or_else(|| {
        CliError::Internal("ProviderManager not available in DI container".to_string())
    })?;

    // Get available providers
    let available_providers = provider_manager
        .get_all_provider_statuses()
        .into_iter()
        .map(|status| ricecoder_tui::model::ProviderInfo {
            id: status.id.clone(),
            name: status.name.clone(),
            state: match status.state {
                ricecoder_providers::provider::manager::ConnectionState::Connected => {
                    ricecoder_tui::model::ProviderConnectionState::Connected
                }
                ricecoder_providers::provider::manager::ConnectionState::Disconnected => {
                    ricecoder_tui::model::ProviderConnectionState::Disconnected
                }
                ricecoder_providers::provider::manager::ConnectionState::Error => {
                    ricecoder_tui::model::ProviderConnectionState::Error
                }
                ricecoder_providers::provider::manager::ConnectionState::Disabled => {
                    ricecoder_tui::model::ProviderConnectionState::Disabled
                }
            },
            models: status.models.iter().map(|m| m.id.clone()).collect(),
            error_message: status.error_message.clone(),
            last_checked: status.last_checked.map(|st| {
                let duration = st.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                chrono::DateTime::from_timestamp(duration.as_secs() as i64, duration.subsec_nanos())
                    .unwrap_or_else(|| chrono::Utc::now())
            }),
        })
        .collect();

    // Get current provider (for now, we'll set this to None and let the TUI handle provider switching)
    let current_provider = None;

    Ok((available_providers, current_provider))
}

/// Launch the TUI application
async fn launch_tui(config: TuiConfig) -> CliResult<()> {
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

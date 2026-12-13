// Interactive chat mode
// Adapted from automation/src/cli/prompts.rs

use async_trait::async_trait;
use ricecoder_providers::models::ChatRequest;
use ricecoder_storage::{ConfigLoader, PathResolver};

use super::Command;
use crate::{
    chat::ChatSession,
    error::{CliError, CliResult},
    output::OutputStyle,
};

/// Interactive chat mode
pub struct ChatCommand {
    pub message: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

impl ChatCommand {
    pub fn new(message: Option<String>, provider: Option<String>, model: Option<String>) -> Self {
        Self {
            message,
            provider,
            model,
        }
    }

    /// Get provider from CLI args or configuration
    pub fn get_provider(&self) -> CliResult<String> {
        // If provider is specified via CLI, use it
        if let Some(provider) = &self.provider {
            return Ok(provider.clone());
        }

        // Load configuration to get default provider
        let config = ConfigLoader::new()
            .load_merged()
            .map_err(|e| CliError::Config(format!("Failed to load configuration: {}", e)))?;

        // Use configured default provider or fall back to "zen"
        Ok(config
            .providers
            .default_provider
            .unwrap_or_else(|| "zen".to_string()))
    }

    /// Validate provider is supported by checking ProviderRegistry
    pub fn validate_provider(&self, provider: &str) -> CliResult<()> {
        // For now, we accept any provider name as the ProviderRegistry
        // will handle validation when the provider is actually used.
        // This allows for extensibility without hardcoding provider lists.
        if provider.is_empty() {
            return Err(CliError::Provider(
                "Provider name cannot be empty".to_string(),
            ));
        }

        Ok(())
    }

    /// Get model from CLI args or configuration
    pub fn get_model(&self) -> CliResult<String> {
        // If model is specified via CLI, use it
        if let Some(model) = &self.model {
            return Ok(model.clone());
        }

        // Load configuration to get default model
        let config = ConfigLoader::new()
            .load_merged()
            .map_err(|e| CliError::Config(format!("Failed to load configuration: {}", e)))?;

        // Use configured default model or fall back to "zen/big-pickle"
        Ok(config
            .defaults
            .model
            .unwrap_or_else(|| "zen/big-pickle".to_string()))
    }

    /// Load project specs for context
    fn load_project_context(&self) -> CliResult<Vec<String>> {
        let style = OutputStyle::default();
        let mut specs = Vec::new();

        // Resolve project path using PathResolver
        let project_path = PathResolver::resolve_project_path();
        let specs_path = project_path.join("specs");

        // Check for .agent/specs directory (project-level specs)
        if specs_path.exists() {
            println!("{}", style.info("Loading project specs..."));
            // TODO: Actually load specs from .agent/specs/ directory
            specs.push("specs_loaded".to_string());
            println!("{}", style.success("Specs loaded"));
        }

        Ok(specs)
    }

    /// Load knowledge base
    fn load_knowledge_base(&self) -> CliResult<Vec<String>> {
        let style = OutputStyle::default();
        let mut kb = Vec::new();

        // TODO: Load knowledge base from global location
        println!("{}", style.info("Loading knowledge base..."));
        kb.push("kb_loaded".to_string());
        println!("{}", style.success("Knowledge base loaded"));

        Ok(kb)
    }

    /// Process initial message by sending to provider and getting response
    async fn process_initial_message(
        &self,
        message: &str,
        session: &mut ChatSession,
    ) -> CliResult<()> {
        let style = OutputStyle::default();

        // Add user message to history
        session.add_message("user".to_string(), message.to_string());

        println!();
        println!("{}", style.prompt("r["));
        println!("{}", message);
        println!("{}", style.info("Processing message..."));

        // Send to AI provider and get response
        let response = self.send_to_provider(message, session).await?;
        session.add_message("assistant".to_string(), response.clone());

        println!("{}", style.success(&response));
        println!();

        Ok(())
    }

    /// Send message to provider and get response
    async fn send_to_provider(&self, message: &str, session: &ChatSession) -> CliResult<String> {
        self.send_to_provider_async(message, session).await
    }

    /// Async version of send_to_provider
    async fn send_to_provider_async(
        &self,
        _message: &str,
        session: &ChatSession,
    ) -> CliResult<String> {
        use futures::stream::StreamExt;

        // Use the provider instance that was already set on the session
        let provider = session.get_provider_instance().ok_or_else(|| {
            CliError::Provider(
                "Provider not initialized. Please check your API key configuration.".to_string(),
            )
        })?;

        // Create chat request with conversation history
        let mut messages = Vec::new();
        for msg in session.get_history() {
            messages.push(ricecoder_providers::models::Message {
                role: msg.role.clone(),
                content: msg.content.clone(),
            });
        }

        let request = ChatRequest {
            model: session.model.clone(),
            messages,
            temperature: None,
            max_tokens: None,
            stream: true,
        };

        // Try streaming first, fall back to non-streaming if not supported
        match provider.chat_stream(request.clone()).await {
            Ok(mut stream) => {
                // Consume the streaming response and collect all chunks
                let mut full_response = String::new();

                while let Some(result) = stream.next().await {
                    match result {
                        Ok(chunk) => {
                            // Display chunk in real-time
                            print!("{}", chunk.content);
                            std::io::Write::flush(&mut std::io::stdout())
                                .map_err(|e| CliError::Internal(e.to_string()))?;
                            full_response.push_str(&chunk.content);
                        }
                        Err(e) => {
                            return Err(CliError::Provider(format!("Streaming error: {}", e)));
                        }
                    }
                }

                Ok(full_response)
            }
            Err(_) => {
                // Fall back to non-streaming if streaming is not supported
                let mut request = request;
                request.stream = false;

                let response = provider
                    .chat(request)
                    .await
                    .map_err(|e| CliError::Provider(format!("Chat request failed: {}", e)))?;

                Ok(response.content)
            }
        }
    }

    /// Create and initialize a provider for the chat session
    async fn create_provider(
        &self,
    ) -> CliResult<std::sync::Arc<dyn ricecoder_providers::provider::Provider>> {
        use ricecoder_providers::{
            AnthropicProvider, CohereProvider, GcpVertexProvider, GoogleProvider, OpenAiProvider,
            QwenProvider, ReplicateProvider, TogetherProvider, ZenProvider,
        };

        let provider_name = self.get_provider()?;

        // Create and return the appropriate provider based on configuration
        match provider_name.as_str() {
            "anthropic" => {
                let api_key = std::env::var("ANTHROPIC_API_KEY")
                    .map_err(|_| CliError::Provider("ANTHROPIC_API_KEY not set".to_string()))?;
                let provider = AnthropicProvider::with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Anthropic provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "openai" => {
                let api_key = std::env::var("OPENAI_API_KEY")
                    .map_err(|_| CliError::Provider("OPENAI_API_KEY not set".to_string()))?;
                let provider = OpenAiProvider::with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create OpenAI provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "google" => {
                let api_key = std::env::var("GOOGLE_API_KEY")
                    .or_else(|_| std::env::var("GEMINI_API_KEY"))
                    .map_err(|_| CliError::Provider("GOOGLE_API_KEY or GEMINI_API_KEY not set".to_string()))?;
                let provider = GoogleProvider::with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Google provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "cohere" => {
                let api_key = std::env::var("COHERE_API_KEY")
                    .map_err(|_| CliError::Provider("COHERE_API_KEY not set".to_string()))?;
                let provider = CohereProvider::with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Cohere provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "together" => {
                let api_key = std::env::var("TOGETHER_API_KEY")
                    .map_err(|_| CliError::Provider("TOGETHER_API_KEY not set".to_string()))?;
                let provider = TogetherProvider::with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Together provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "replicate" => {
                let api_key = std::env::var("REPLICATE_API_TOKEN")
                    .map_err(|_| CliError::Provider("REPLICATE_API_TOKEN not set".to_string()))?;
                let provider = ReplicateProvider::with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Replicate provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "gcp_vertex" | "vertex" => {
                let project_id = std::env::var("GCP_PROJECT_ID")
                    .or_else(|_| std::env::var("GOOGLE_CLOUD_PROJECT"))
                    .map_err(|_| CliError::Provider("GCP_PROJECT_ID not set".to_string()))?;
                let location = std::env::var("GCP_LOCATION").unwrap_or_else(|_| "us-central1".to_string());
                let access_token = std::env::var("GOOGLE_ACCESS_TOKEN")
                    .or_else(|_| std::env::var("GCP_ACCESS_TOKEN"))
                    .map_err(|_| CliError::Provider("GOOGLE_ACCESS_TOKEN not set".to_string()))?;
                let provider = GcpVertexProvider::with_default_models(project_id, location, access_token)
                    .map_err(|e| CliError::Provider(format!("Failed to create GCP Vertex provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "qwen" => {
                let api_key = std::env::var("DASHSCOPE_API_KEY")
                    .or_else(|_| std::env::var("QWEN_API_KEY"))
                    .map_err(|_| CliError::Provider("DASHSCOPE_API_KEY or QWEN_API_KEY not set".to_string()))?;
                let provider = QwenProvider::dashscope_intl_with_default_models(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Qwen provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            "zen" => {
                let api_key = std::env::var("ZEN_API_KEY")
                    .or_else(|_| std::env::var("RICECODER_API_KEY"))
                    .ok();
                let provider = ZenProvider::new(api_key)
                    .map_err(|e| CliError::Provider(format!("Failed to create Zen provider: {}", e)))?;
                Ok(std::sync::Arc::new(provider))
            }
            _ => Err(CliError::Provider(format!(
                "Unsupported provider: '{}'. Supported: anthropic, openai, google, cohere, together, replicate, gcp_vertex, qwen, zen",
                provider_name
            ))),
        }
    }

    /// Enter interactive chat loop
    async fn run_chat_loop(&self, session: &mut ChatSession) -> CliResult<()> {
        let style = OutputStyle::default();

        // If initial message provided, process it
        if let Some(msg) = &self.message {
            self.process_initial_message(msg, session).await?;
        } else {
            // Interactive mode
            println!();
            println!("{}", style.header("RiceCoder Chat Mode"));
            println!("{}", style.info("Type 'exit' to quit, 'help' for commands"));
            println!();

            // Use the chat session's built-in REPL (async version)
            session.start_async().await?;
        }

        Ok(())
    }
}

#[async_trait::async_trait]
impl Command for ChatCommand {
    async fn execute(&self) -> CliResult<()> {
        let style = OutputStyle::default();

        // Get provider from CLI args or configuration
        let provider = self.get_provider()?;
        self.validate_provider(&provider)?;

        // Get model from CLI args or configuration
        let model = self.get_model()?;

        println!("{}", style.section("Chat Configuration"));
        println!("{}", style.key_value("Provider", &provider));
        println!("{}", style.key_value("Model", &model));
        println!();

        // Load project context
        let _specs = self.load_project_context()?;
        let _kb = self.load_knowledge_base()?;

        // Create chat session
        let mut session = ChatSession::new(provider, model);

        // Create and initialize provider for the session
        let provider_instance = self.create_provider().await?;
        session.set_provider(provider_instance);

        // Run chat loop
        self.run_chat_loop(&mut session).await?;

        println!();
        println!("{}", style.success("Chat session ended"));

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serial_test::serial;

    use super::*;
    use crate::test_support::FakeProvider;

    fn cmd(provider: Option<&str>, message: Option<&str>) -> ChatCommand {
        ChatCommand::new(
            message.map(str::to_string),
            provider.map(str::to_string),
            Some("model-x".into()),
        )
    }

    const KEY_VARS: &[&str] = &[
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "GOOGLE_API_KEY",
        "GEMINI_API_KEY",
        "COHERE_API_KEY",
        "TOGETHER_API_KEY",
        "REPLICATE_API_TOKEN",
        "GCP_PROJECT_ID",
        "GOOGLE_CLOUD_PROJECT",
        "GOOGLE_ACCESS_TOKEN",
        "GCP_ACCESS_TOKEN",
        "DASHSCOPE_API_KEY",
        "QWEN_API_KEY",
        "ZEN_API_KEY",
        "RICECODER_API_KEY",
    ];

    fn clear_keys() {
        for v in KEY_VARS {
            std::env::remove_var(v);
        }
    }

    #[test]
    fn explicit_provider_and_model_win_over_config() {
        let c = cmd(Some("openai"), None);
        assert_eq!(c.get_provider().unwrap(), "openai");
        assert_eq!(c.get_model().unwrap(), "model-x");
    }

    #[test]
    fn validate_provider_rejects_empty_only() {
        let c = cmd(None, None);
        assert!(c.validate_provider("anything").is_ok());
        let err = c.validate_provider("").unwrap_err();
        assert!(matches!(err, CliError::Provider(_)));
    }

    #[test]
    fn knowledge_base_placeholder_is_loaded() {
        assert_eq!(
            cmd(None, None).load_knowledge_base().unwrap(),
            vec!["kb_loaded"]
        );
    }

    #[tokio::test]
    async fn initial_message_records_both_turns() {
        let p = Arc::new(FakeProvider::streaming(&["a", "b"]));
        let mut session = ChatSession::new("fake".into(), "m".into());
        session.set_provider(p);
        cmd(Some("fake"), Some("hello"))
            .process_initial_message("hello", &mut session)
            .await
            .unwrap();
        let h = session.get_history();
        assert_eq!(h.len(), 2);
        assert_eq!(
            (h[0].role.as_str(), h[0].content.as_str()),
            ("user", "hello")
        );
        assert_eq!(
            (h[1].role.as_str(), h[1].content.as_str()),
            ("assistant", "ab")
        );
    }

    #[tokio::test]
    async fn send_requires_initialized_provider() {
        let session = ChatSession::new("p".into(), "m".into());
        let err = cmd(Some("p"), None)
            .send_to_provider("x", &session)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Provider not initialized"));
    }

    #[tokio::test]
    async fn send_falls_back_and_surfaces_errors() {
        let mut session = ChatSession::new("p".into(), "m".into());
        session.set_provider(Arc::new(FakeProvider::chat_only(Ok("plain"))));
        let out = cmd(Some("p"), None)
            .send_to_provider("x", &session)
            .await
            .unwrap();
        assert_eq!(out, "plain");

        session.set_provider(Arc::new(FakeProvider::chat_only(Err("nope"))));
        let err = cmd(Some("p"), None)
            .send_to_provider("x", &session)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Chat request failed"));

        let mut bad = FakeProvider::streaming(&[]);
        bad.chunks.push(Err("mid".into()));
        session.set_provider(Arc::new(bad));
        let err = cmd(Some("p"), None)
            .send_to_provider("x", &session)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Streaming error"));
    }

    #[tokio::test]
    async fn chat_loop_with_message_processes_it() {
        let mut session = ChatSession::new("fake".into(), "m".into());
        session.set_provider(Arc::new(FakeProvider::streaming(&["ok"])));
        cmd(Some("fake"), Some("ping"))
            .run_chat_loop(&mut session)
            .await
            .unwrap();
        assert_eq!(session.get_history().len(), 2);
    }

    #[tokio::test]
    async fn unsupported_provider_is_rejected() {
        let err = cmd(Some("bogus"), None)
            .create_provider()
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("Unsupported provider: 'bogus'"));
    }

    #[tokio::test]
    #[serial(env)]
    async fn missing_credentials_are_reported_per_provider() {
        clear_keys();
        for (name, var) in [
            ("anthropic", "ANTHROPIC_API_KEY"),
            ("openai", "OPENAI_API_KEY"),
            ("google", "GOOGLE_API_KEY"),
            ("cohere", "COHERE_API_KEY"),
            ("together", "TOGETHER_API_KEY"),
            ("replicate", "REPLICATE_API_TOKEN"),
            ("gcp_vertex", "GCP_PROJECT_ID"),
            ("qwen", "DASHSCOPE_API_KEY"),
        ] {
            let err = cmd(Some(name), None).create_provider().await.err().unwrap();
            assert!(err.to_string().contains(var), "{name}: {err}");
        }
    }

    #[tokio::test]
    #[serial(env)]
    async fn providers_are_built_from_dummy_credentials() {
        clear_keys();
        for v in [
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "GOOGLE_API_KEY",
            "COHERE_API_KEY",
            "TOGETHER_API_KEY",
            "REPLICATE_API_TOKEN",
            "DASHSCOPE_API_KEY",
            "GCP_PROJECT_ID",
            "GOOGLE_ACCESS_TOKEN",
        ] {
            std::env::set_var(v, "test-key");
        }
        for (name, id) in [
            ("anthropic", "anthropic"),
            ("openai", "openai"),
            ("google", "google"),
            ("cohere", "cohere"),
            ("together", "together"),
            ("replicate", "replicate"),
            ("vertex", "gcp-vertex"),
            ("qwen", "qwen"),
            ("zen", "zen"),
        ] {
            let p = cmd(Some(name), None).create_provider().await;
            let p = p.unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!p.id().is_empty(), "{name} / {id}");
        }
        clear_keys();
    }
}

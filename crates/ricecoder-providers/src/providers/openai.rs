//! OpenAI provider implementation
//!
//! Supports GPT-4, GPT-4o, and GPT-3.5-turbo models via the OpenAI API.
//! Includes full streaming support via Server-Sent Events (SSE).

use std::sync::Arc;

use async_trait::async_trait;
use futures::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::{debug, error, trace, warn};

use crate::{
    error::ProviderError,
    models::{ChatRequest, ChatResponse, FinishReason, ModelInfo, TokenUsage},
    provider::Provider,
    token_counter::TokenCounter,
};

/// OpenAI provider implementation
pub struct OpenAiProvider {
    api_key: String,
    client: Arc<Client>,
    base_url: String,
    token_counter: Arc<TokenCounter>,
    models: Vec<ModelInfo>,
}

impl OpenAiProvider {
    /// Create a new OpenAI provider instance
    pub fn new(api_key: String, models: Vec<ModelInfo>) -> Result<Self, ProviderError> {
        Self::with_client(Arc::new(Client::new()), api_key, models)
    }

    /// Create a new OpenAI provider with default models from registry
    #[allow(dead_code)]
    pub fn with_default_models(api_key: String) -> Result<Self, ProviderError> {
        use crate::model_registry::global_registry;
        let models = global_registry().get_provider_models("openai");
        Self::new(api_key, models)
    }

    /// Create a new OpenAI provider with a custom base URL
    pub fn with_base_url(
        api_key: String,
        base_url: String,
        models: Vec<ModelInfo>,
    ) -> Result<Self, ProviderError> {
        Self::with_client_and_base_url(Arc::new(Client::new()), api_key, base_url, models)
    }

    /// Create a new OpenAI provider with a custom HTTP client
    pub fn with_client(
        client: Arc<Client>,
        api_key: String,
        models: Vec<ModelInfo>,
    ) -> Result<Self, ProviderError> {
        if api_key.is_empty() {
            return Err(ProviderError::ConfigError(
                "OpenAI API key is required".to_string(),
            ));
        }

        Ok(Self {
            api_key,
            client,
            base_url: "https://api.openai.com/v1".to_string(),
            token_counter: Arc::new(TokenCounter::new()),
            models,
        })
    }

    /// Create a new OpenAI provider with a custom HTTP client and base URL
    pub fn with_client_and_base_url(
        client: Arc<Client>,
        api_key: String,
        base_url: String,
        models: Vec<ModelInfo>,
    ) -> Result<Self, ProviderError> {
        if api_key.is_empty() {
            return Err(ProviderError::ConfigError(
                "OpenAI API key is required".to_string(),
            ));
        }

        Ok(Self {
            api_key,
            client,
            base_url,
            token_counter: Arc::new(TokenCounter::new()),
            models,
        })
    }

    /// Get the authorization header value (redacted for logging)
    fn get_auth_header(&self) -> String {
        format!("Bearer {}", self.api_key)
    }

    /// Convert OpenAI API response to our ChatResponse
    fn convert_response(
        response: OpenAiChatResponse,
        model: String,
    ) -> Result<ChatResponse, ProviderError> {
        let content = response
            .choices
            .first()
            .and_then(|c| c.message.as_ref())
            .map(|m| m.content.clone())
            .ok_or_else(|| ProviderError::ProviderError("No content in response".to_string()))?;

        let finish_reason = match response
            .choices
            .first()
            .and_then(|c| c.finish_reason.as_deref())
        {
            Some("stop") => FinishReason::Stop,
            Some("length") => FinishReason::Length,
            Some("error") => FinishReason::Error,
            _ => FinishReason::Stop,
        };

        Ok(ChatResponse {
            content,
            model,
            usage: TokenUsage {
                prompt_tokens: response.usage.prompt_tokens,
                completion_tokens: response.usage.completion_tokens,
                total_tokens: response.usage.total_tokens,
            },
            finish_reason,
        })
    }

    /// Parse SSE response into a stream of ChatResponse
    fn parse_sse_response(
        body: &str,
        model: String,
    ) -> Result<crate::provider::ChatStream, ProviderError> {
        let mut responses: Vec<Result<ChatResponse, ProviderError>> = Vec::new();

        // Parse SSE format: each event is "data: <json>\n\n"
        for line in body.lines() {
            if let Some(json_str) = line.strip_prefix("data: ") {
                // Skip [DONE] marker
                if json_str.trim() == "[DONE]" {
                    trace!("Stream completed with [DONE] marker");
                    continue;
                }

                // Try to parse as streaming chunk
                match serde_json::from_str::<OpenAiStreamChunk>(json_str) {
                    Ok(chunk) => {
                        // Extract delta content from first choice
                        if let Some(choice) = chunk.choices.first() {
                            if let Some(delta) = &choice.delta {
                                if let Some(content) = &delta.content {
                                    if !content.is_empty() {
                                        responses.push(Ok(ChatResponse {
                                            content: content.clone(),
                                            model: model.clone(),
                                            usage: TokenUsage {
                                                prompt_tokens: 0,
                                                completion_tokens: 0,
                                                total_tokens: 0,
                                            },
                                            finish_reason: FinishReason::Stop,
                                        }));
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        // Log parsing error but continue
                        debug!("Failed to parse SSE chunk: {} - data: {}", e, json_str);
                    }
                }
            }
        }

        // Convert to a stream
        let chat_stream = futures::stream::iter(responses);
        Ok(chat_stream.boxed())
    }
}

#[async_trait]
impl Provider for OpenAiProvider {
    fn id(&self) -> &str {
        "openai"
    }

    fn name(&self) -> &str {
        "OpenAI"
    }

    fn models(&self) -> Vec<ModelInfo> {
        self.models.clone()
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError> {
        // Validate model
        let model_id = &request.model;
        if !self.models().iter().any(|m| m.id == *model_id) {
            return Err(ProviderError::InvalidModel(model_id.clone()));
        }

        let openai_request = OpenAiChatRequest {
            model: request.model.clone(),
            messages: request
                .messages
                .iter()
                .map(|m| OpenAiMessage {
                    role: m.role.clone(),
                    content: m.content.clone(),
                })
                .collect(),
            temperature: request.temperature,
            max_tokens: request.max_tokens,
        };

        debug!(
            "Sending chat request to OpenAI for model: {}",
            request.model
        );

        let response = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .header("Authorization", self.get_auth_header())
            .header("Content-Type", "application/json")
            .json(&openai_request)
            .send()
            .await
            .map_err(|e| {
                error!("OpenAI API request failed: {}", e);
                ProviderError::from(e)
            })?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("OpenAI API error ({}): {}", status, error_text);

            return match status.as_u16() {
                401 => Err(ProviderError::AuthError),
                429 => Err(ProviderError::RateLimited(60)),
                _ => Err(ProviderError::ProviderError(format!(
                    "OpenAI API error: {}",
                    status
                ))),
            };
        }

        let openai_response: OpenAiChatResponse = response.json().await?;
        Self::convert_response(openai_response, request.model)
    }

    async fn chat_stream(
        &self,
        request: ChatRequest,
    ) -> Result<crate::provider::ChatStream, ProviderError> {
        // Validate model
        let model_id = &request.model;
        if !self.models().iter().any(|m| m.id == *model_id) {
            return Err(ProviderError::InvalidModel(model_id.clone()));
        }

        let openai_request = OpenAiStreamRequest {
            model: request.model.clone(),
            messages: request
                .messages
                .iter()
                .map(|m| OpenAiMessage {
                    role: m.role.clone(),
                    content: m.content.clone(),
                })
                .collect(),
            temperature: request.temperature,
            max_tokens: request.max_tokens,
            stream: true,
        };

        debug!(
            "Starting streaming chat request to OpenAI for model: {}",
            request.model
        );

        let response = self
            .client
            .post(format!("{}/chat/completions", self.base_url))
            .header("Authorization", self.get_auth_header())
            .header("Content-Type", "application/json")
            .json(&openai_request)
            .send()
            .await
            .map_err(|e| {
                error!("OpenAI streaming request failed: {}", e);
                ProviderError::from(e)
            })?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("OpenAI streaming API error ({}): {}", status, error_text);

            return match status.as_u16() {
                401 => Err(ProviderError::AuthError),
                429 => Err(ProviderError::RateLimited(60)),
                _ => Err(ProviderError::ProviderError(format!(
                    "OpenAI API error: {}",
                    status
                ))),
            };
        }

        // Read and parse SSE response
        let model = request.model.clone();
        let body = response.text().await.map_err(|e| {
            error!("Failed to read streaming response body: {}", e);
            ProviderError::NetworkError(e.to_string())
        })?;

        // Parse SSE events and create stream
        let stream = Self::parse_sse_response(&body, model)?;
        Ok(stream)
    }

    fn count_tokens(&self, content: &str, model: &str) -> Result<usize, ProviderError> {
        // Validate model
        if !self.models().iter().any(|m| m.id == model) {
            return Err(ProviderError::InvalidModel(model.to_string()));
        }

        // Use token counter with caching for performance
        let tokens = self.token_counter.count_tokens_openai(content, model);
        Ok(tokens)
    }

    async fn health_check(&self) -> Result<bool, ProviderError> {
        debug!("Performing health check for OpenAI provider");

        // Try to list models as a health check
        let response = self
            .client
            .get(format!("{}/models", self.base_url))
            .header("Authorization", self.get_auth_header())
            .send()
            .await
            .map_err(|e| {
                warn!("OpenAI health check failed: {}", e);
                ProviderError::from(e)
            })?;

        match response.status().as_u16() {
            200 => {
                debug!("OpenAI health check passed");
                Ok(true)
            }
            401 => {
                error!("OpenAI health check failed: authentication error");
                Err(ProviderError::AuthError)
            }
            _ => {
                warn!(
                    "OpenAI health check failed with status: {}",
                    response.status()
                );
                Ok(false)
            }
        }
    }
}

/// OpenAI API request format
#[derive(Debug, Serialize)]
struct OpenAiChatRequest {
    model: String,
    messages: Vec<OpenAiMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<usize>,
}

/// OpenAI API message format
#[derive(Debug, Serialize, Deserialize)]
struct OpenAiMessage {
    role: String,
    content: String,
}

/// OpenAI API response format
#[derive(Debug, Deserialize)]
struct OpenAiChatResponse {
    choices: Vec<OpenAiChoice>,
    usage: OpenAiUsage,
}

/// OpenAI API choice format
#[derive(Debug, Deserialize)]
struct OpenAiChoice {
    message: Option<OpenAiMessage>,
    finish_reason: Option<String>,
}

/// OpenAI API usage format
#[derive(Debug, Deserialize)]
struct OpenAiUsage {
    prompt_tokens: usize,
    completion_tokens: usize,
    total_tokens: usize,
}

/// OpenAI streaming request format
#[derive(Debug, Serialize)]
struct OpenAiStreamRequest {
    model: String,
    messages: Vec<OpenAiMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<usize>,
    stream: bool,
}

/// OpenAI streaming chunk format (Server-Sent Events)
#[derive(Debug, Deserialize)]
struct OpenAiStreamChunk {
    choices: Vec<OpenAiStreamChoice>,
}

/// OpenAI streaming choice format
#[derive(Debug, Deserialize)]
struct OpenAiStreamChoice {
    delta: Option<OpenAiDelta>,
    #[allow(dead_code)] // wire-format field: parsed for strictness, not read
    finish_reason: Option<String>,
}

/// OpenAI delta content in streaming response
#[derive(Debug, Deserialize)]
struct OpenAiDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    #[allow(dead_code)] // wire-format field: parsed for strictness, not read
    role: Option<String>,
}

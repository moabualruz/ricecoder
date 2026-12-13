//! Test doubles shared by unit tests

use std::sync::Mutex;

use async_trait::async_trait;
use futures::stream;
use ricecoder_providers::{
    models::{ChatRequest, ChatResponse, FinishReason, ModelInfo, TokenUsage},
    provider::{ChatStream, Provider},
    ProviderError,
};

/// Scripted provider that records the requests it receives
pub struct FakeProvider {
    pub chunks: Vec<Result<String, String>>,
    pub stream_supported: bool,
    pub chat_reply: Result<String, String>,
    pub requests: Mutex<Vec<ChatRequest>>,
}

impl FakeProvider {
    pub fn streaming(chunks: &[&str]) -> Self {
        Self {
            chunks: chunks.iter().map(|c| Ok(c.to_string())).collect(),
            stream_supported: true,
            chat_reply: Ok("unused".into()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn chat_only(reply: Result<&str, &str>) -> Self {
        Self {
            chunks: vec![],
            stream_supported: false,
            chat_reply: reply.map(str::to_string).map_err(str::to_string),
            requests: Mutex::new(Vec::new()),
        }
    }
}

fn response(content: String) -> ChatResponse {
    ChatResponse {
        content,
        model: "fake".into(),
        usage: TokenUsage {
            prompt_tokens: 1,
            completion_tokens: 1,
            total_tokens: 2,
        },
        finish_reason: FinishReason::Stop,
    }
}

#[async_trait]
impl Provider for FakeProvider {
    fn id(&self) -> &str {
        "fake"
    }

    fn name(&self) -> &str {
        "Fake"
    }

    fn models(&self) -> Vec<ModelInfo> {
        vec![]
    }

    async fn chat(&self, request: ChatRequest) -> Result<ChatResponse, ProviderError> {
        self.requests.lock().unwrap().push(request);
        self.chat_reply
            .clone()
            .map(response)
            .map_err(ProviderError::ProviderError)
    }

    async fn chat_stream(&self, request: ChatRequest) -> Result<ChatStream, ProviderError> {
        self.requests.lock().unwrap().push(request);
        if !self.stream_supported {
            return Err(ProviderError::ProviderError("no streaming".into()));
        }
        let items: Vec<_> = self
            .chunks
            .iter()
            .cloned()
            .map(|c| c.map(response).map_err(ProviderError::ProviderError))
            .collect();
        Ok(Box::pin(stream::iter(items)))
    }

    fn count_tokens(&self, content: &str, _model: &str) -> Result<usize, ProviderError> {
        Ok(content.len())
    }

    async fn health_check(&self) -> Result<bool, ProviderError> {
        Ok(true)
    }
}

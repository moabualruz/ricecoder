//! Shared test doubles for provider tests.
#![allow(dead_code)]

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use async_trait::async_trait;
use futures::StreamExt;
use ricecoder_providers::{
    models::{
        Capability, ChatRequest, ChatResponse, FinishReason, Message, ModelInfo, Pricing,
        TokenUsage,
    },
    provider::{ChatStream, Provider},
    ProviderError,
};

pub fn model(id: &str, provider: &str) -> ModelInfo {
    ModelInfo {
        id: id.to_string(),
        name: format!("{id} name"),
        provider: provider.to_string(),
        context_window: 8000,
        capabilities: vec![Capability::Chat, Capability::Code],
        pricing: Some(Pricing {
            input_per_1k_tokens: 1.0,
            output_per_1k_tokens: 2.0,
        }),
        is_free: false,
    }
}

pub fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![Message {
            role: "user".into(),
            content: "hi".into(),
        }],
        temperature: None,
        max_tokens: None,
        stream: false,
    }
}

pub fn response(content: &str) -> ChatResponse {
    ChatResponse {
        content: content.to_string(),
        model: "m".to_string(),
        usage: TokenUsage {
            prompt_tokens: 1000,
            completion_tokens: 500,
            total_tokens: 1500,
        },
        finish_reason: FinishReason::Stop,
    }
}

pub enum Health {
    Ok(bool),
    Err(ProviderError),
    Hang,
}

/// Scripted provider: pops queued chat results, then repeats the fallback.
pub struct MockProvider {
    pub id: String,
    pub models: Vec<ModelInfo>,
    pub script: Mutex<VecDeque<Result<ChatResponse, ProviderError>>>,
    pub fallback: Result<ChatResponse, ProviderError>,
    pub hang: bool,
    pub health: Health,
    pub chat_calls: AtomicUsize,
    pub health_calls: AtomicUsize,
}

impl MockProvider {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            models: vec![model(&format!("{id}-model"), id)],
            script: Mutex::new(VecDeque::new()),
            fallback: Ok(response("ok")),
            hang: false,
            health: Health::Ok(true),
            chat_calls: AtomicUsize::new(0),
            health_calls: AtomicUsize::new(0),
        }
    }
    pub fn scripted(self, items: Vec<Result<ChatResponse, ProviderError>>) -> Self {
        *self.script.lock().unwrap() = items.into();
        self
    }
    pub fn fallback(mut self, f: Result<ChatResponse, ProviderError>) -> Self {
        self.fallback = f;
        self
    }
    pub fn hanging(mut self) -> Self {
        self.hang = true;
        self
    }
    pub fn health(mut self, h: Health) -> Self {
        self.health = h;
        self
    }
    pub fn models(mut self, m: Vec<ModelInfo>) -> Self {
        self.models = m;
        self
    }
    pub fn arc(self) -> Arc<MockProvider> {
        Arc::new(self)
    }
    pub fn calls(&self) -> usize {
        self.chat_calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        "Mock Provider"
    }
    fn models(&self) -> Vec<ModelInfo> {
        self.models.clone()
    }
    async fn chat(&self, _r: ChatRequest) -> Result<ChatResponse, ProviderError> {
        self.chat_calls.fetch_add(1, Ordering::SeqCst);
        if self.hang {
            futures::future::pending::<()>().await;
        }
        let next = self.script.lock().unwrap().pop_front();
        next.unwrap_or_else(|| self.fallback.clone())
    }
    async fn chat_stream(&self, r: ChatRequest) -> Result<ChatStream, ProviderError> {
        let resp = self.chat(r).await?;
        Ok(futures::stream::iter(vec![Ok(resp)]).boxed())
    }
    fn count_tokens(&self, content: &str, _m: &str) -> Result<usize, ProviderError> {
        Ok(content.len())
    }
    async fn health_check(&self) -> Result<bool, ProviderError> {
        self.health_calls.fetch_add(1, Ordering::SeqCst);
        match &self.health {
            Health::Ok(b) => Ok(*b),
            Health::Err(e) => Err(e.clone()),
            Health::Hang => {
                futures::future::pending::<()>().await;
                unreachable!()
            }
        }
    }
}

//! OpenAI and Anthropic providers against a loopback mock server.

use futures::StreamExt;
use mockito::{Matcher, Server};
use ricecoder_providers::{
    models::{Capability, ChatRequest, FinishReason, Message, ModelInfo},
    provider::Provider,
    AnthropicProvider, OpenAiProvider, ProviderError,
};
use serde_json::json;

fn model(id: &str, provider: &str) -> ModelInfo {
    ModelInfo {
        id: id.to_string(),
        name: id.to_string(),
        provider: provider.to_string(),
        context_window: 8192,
        capabilities: vec![Capability::Chat],
        pricing: None,
        is_free: false,
    }
}

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![
            Message {
                role: "system".into(),
                content: "be brief".into(),
            },
            Message {
                role: "user".into(),
                content: "hello".into(),
            },
        ],
        temperature: Some(0.25),
        max_tokens: Some(77),
        stream: false,
    }
}

async fn collect(s: ricecoder_providers::provider::ChatStream) -> Vec<String> {
    s.map(|r| r.unwrap().content).collect().await
}

// ---------------- OpenAI ----------------

fn openai(server: &Server) -> OpenAiProvider {
    OpenAiProvider::with_base_url(
        "test-key".into(),
        server.url(),
        vec![model("gpt-x", "openai")],
    )
    .unwrap()
}

#[test]
fn openai_construction_and_info() {
    assert!(matches!(
        OpenAiProvider::new(String::new(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    assert!(OpenAiProvider::with_base_url(String::new(), "http://x".into(), vec![]).is_err());
    let p = OpenAiProvider::new("test-key".into(), vec![model("gpt-x", "openai")]).unwrap();
    assert_eq!((p.id(), p.name()), ("openai", "OpenAI"));
    assert_eq!(p.models().len(), 1);
    assert!(p.count_tokens("hello world", "gpt-x").unwrap() > 0);
    assert_eq!(
        p.count_tokens("x", "other"),
        Err(ProviderError::InvalidModel("other".into()))
    );
    let d = OpenAiProvider::with_default_models("test-key".into()).unwrap();
    assert_eq!(
        d.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("openai")
            .len()
    );
}

#[tokio::test]
async fn openai_chat_request_shape_and_response() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/chat/completions")
        .match_header("authorization", "Bearer test-key")
        .match_header("content-type", "application/json")
        .match_body(Matcher::PartialJson(json!({
            "model": "gpt-x",
            "max_tokens": 77,
            "messages": [
                {"role": "system", "content": "be brief"},
                {"role": "user", "content": "hello"}
            ]
        })))
        .with_body(json!({
            "choices": [{"message": {"role": "assistant", "content": "ok"}, "finish_reason": "length"}],
            "usage": {"prompt_tokens": 4, "completion_tokens": 6, "total_tokens": 10}
        }).to_string())
        .create_async()
        .await;
    let r = openai(&server).chat(request("gpt-x")).await.unwrap();
    assert_eq!(r.content, "ok");
    assert_eq!(r.model, "gpt-x");
    assert_eq!(r.finish_reason, FinishReason::Length);
    assert_eq!(
        (
            r.usage.prompt_tokens,
            r.usage.completion_tokens,
            r.usage.total_tokens
        ),
        (4, 6, 10)
    );
    m.assert_async().await;
}

#[tokio::test]
async fn openai_finish_reason_mapping_and_empty_choices() {
    for (raw, expected) in [
        ("stop", FinishReason::Stop),
        ("error", FinishReason::Error),
        ("weird", FinishReason::Stop),
    ] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/chat/completions")
            .with_body(json!({
                "choices": [{"message": {"role": "assistant", "content": "c"}, "finish_reason": raw}],
                "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}
            }).to_string())
            .create_async()
            .await;
        assert_eq!(
            openai(&server)
                .chat(request("gpt-x"))
                .await
                .unwrap()
                .finish_reason,
            expected
        );
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", "/chat/completions")
        .with_body(json!({"choices": [], "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}}).to_string())
        .create_async()
        .await;
    assert_eq!(
        openai(&server).chat(request("gpt-x")).await.unwrap_err(),
        ProviderError::ProviderError("No content in response".into())
    );
}

#[tokio::test]
async fn openai_error_mapping() {
    for (status, expected) in [
        (401usize, ProviderError::AuthError),
        (429, ProviderError::RateLimited(60)),
    ] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/chat/completions")
            .with_status(status)
            .expect(2)
            .create_async()
            .await;
        let p = openai(&server);
        assert_eq!(p.chat(request("gpt-x")).await.unwrap_err(), expected);
        assert_eq!(
            p.chat_stream(request("gpt-x")).await.err().unwrap(),
            expected
        );
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", "/chat/completions")
        .with_status(502)
        .expect(2)
        .create_async()
        .await;
    let p = openai(&server);
    assert!(
        matches!(p.chat(request("gpt-x")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("502"))
    );
    assert!(
        matches!(p.chat_stream(request("gpt-x")).await.err().unwrap(), ProviderError::ProviderError(m) if m.contains("502"))
    );

    let p = openai(&server);
    assert_eq!(
        p.chat(request("nope")).await.unwrap_err(),
        ProviderError::InvalidModel("nope".into())
    );
    assert_eq!(
        p.chat_stream(request("nope")).await.err().unwrap(),
        ProviderError::InvalidModel("nope".into())
    );

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/chat/completions")
        .with_body("not-json")
        .create_async()
        .await;
    assert!(openai(&server).chat(request("gpt-x")).await.is_err());
}

#[tokio::test]
async fn openai_stream_parses_sse_and_skips_noise() {
    let mut server = Server::new_async().await;
    let sse = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
data: garbage\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\n\
data: {\"choices\":[]}\n\n\
data: [DONE]\n\n";
    let m = server
        .mock("POST", "/chat/completions")
        .match_body(Matcher::PartialJson(
            json!({"stream": true, "model": "gpt-x"}),
        ))
        .with_body(sse)
        .create_async()
        .await;
    let s = openai(&server).chat_stream(request("gpt-x")).await.unwrap();
    assert_eq!(collect(s).await, vec!["Hel", "lo"]);
    m.assert_async().await;
}

#[tokio::test]
async fn openai_health_check() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/models")
        .match_header("authorization", "Bearer test-key")
        .with_body("{}")
        .create_async()
        .await;
    assert!(openai(&server).health_check().await.unwrap());
    m.assert_async().await;

    for (status, ok) in [(500usize, Some(false)), (401, None)] {
        let mut server = Server::new_async().await;
        server
            .mock("GET", "/models")
            .with_status(status)
            .create_async()
            .await;
        let r = openai(&server).health_check().await;
        match ok {
            Some(v) => assert_eq!(r.unwrap(), v),
            None => assert_eq!(r.unwrap_err(), ProviderError::AuthError),
        }
    }
}

// ---------------- Anthropic ----------------

fn anthropic(server: &Server) -> AnthropicProvider {
    AnthropicProvider::with_base_url(
        "test-key".into(),
        server.url(),
        vec![model("claude-x", "anthropic")],
    )
    .unwrap()
}

#[test]
fn anthropic_construction_and_info() {
    assert!(matches!(
        AnthropicProvider::new(String::new(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    assert!(AnthropicProvider::with_base_url(String::new(), "http://x".into(), vec![]).is_err());
    let p =
        AnthropicProvider::new("test-key".into(), vec![model("claude-x", "anthropic")]).unwrap();
    assert_eq!((p.id(), p.name()), ("anthropic", "Anthropic"));
    assert!(p.count_tokens("some text", "claude-x").unwrap() > 0);
    assert_eq!(
        p.count_tokens("x", "z"),
        Err(ProviderError::InvalidModel("z".into()))
    );
    let d = AnthropicProvider::with_default_models("test-key".into()).unwrap();
    assert_eq!(
        d.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("anthropic")
            .len()
    );
}

#[tokio::test]
async fn anthropic_chat_request_shape_and_response() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/messages")
        .match_header("x-api-key", "test-key")
        .match_header("anthropic-version", "2023-06-01")
        .match_body(Matcher::PartialJson(json!({
            "model": "claude-x", "max_tokens": 77,
            "messages": [{"role": "system", "content": "be brief"}, {"role": "user", "content": "hello"}]
        })))
        .with_body(json!({
            "content": [{"type": "text", "text": "answer"}],
            "usage": {"input_tokens": 5, "output_tokens": 7},
            "stop_reason": "max_tokens"
        }).to_string())
        .create_async()
        .await;
    let r = anthropic(&server).chat(request("claude-x")).await.unwrap();
    assert_eq!(r.content, "answer");
    assert_eq!(r.finish_reason, FinishReason::Length);
    assert_eq!(
        (
            r.usage.prompt_tokens,
            r.usage.completion_tokens,
            r.usage.total_tokens
        ),
        (5, 7, 12)
    );
    m.assert_async().await;
}

#[tokio::test]
async fn anthropic_default_max_tokens_and_stop_reasons() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/messages")
        .match_body(Matcher::PartialJson(json!({"max_tokens": 1024})))
        .with_body(json!({"content": [{"text": "t"}], "usage": {"input_tokens": 1, "output_tokens": 1}, "stop_reason": "end_turn"}).to_string())
        .create_async()
        .await;
    let mut req = request("claude-x");
    req.max_tokens = None;
    req.temperature = None;
    let r = anthropic(&server).chat(req).await.unwrap();
    assert_eq!(r.finish_reason, FinishReason::Stop);
    m.assert_async().await;

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/messages")
        .with_body(
            json!({"content": [], "usage": {"input_tokens": 1, "output_tokens": 1}}).to_string(),
        )
        .create_async()
        .await;
    assert_eq!(
        anthropic(&server)
            .chat(request("claude-x"))
            .await
            .unwrap_err(),
        ProviderError::ProviderError("No content in response".into())
    );
}

#[tokio::test]
async fn anthropic_error_mapping() {
    for (status, expected) in [
        (401usize, ProviderError::AuthError),
        (429, ProviderError::RateLimited(60)),
    ] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/messages")
            .with_status(status)
            .expect(2)
            .create_async()
            .await;
        let p = anthropic(&server);
        assert_eq!(p.chat(request("claude-x")).await.unwrap_err(), expected);
        assert_eq!(
            p.chat_stream(request("claude-x")).await.err().unwrap(),
            expected
        );
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", "/messages")
        .with_status(500)
        .expect(2)
        .create_async()
        .await;
    let p = anthropic(&server);
    assert!(
        matches!(p.chat(request("claude-x")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("500"))
    );
    assert!(matches!(
        p.chat_stream(request("claude-x")).await.err().unwrap(),
        ProviderError::ProviderError(_)
    ));
    assert_eq!(
        p.chat(request("bad")).await.unwrap_err(),
        ProviderError::InvalidModel("bad".into())
    );
    assert_eq!(
        p.chat_stream(request("bad")).await.err().unwrap(),
        ProviderError::InvalidModel("bad".into())
    );
}

#[tokio::test]
async fn anthropic_stream_only_emits_content_deltas() {
    let mut server = Server::new_async().await;
    let sse = "event: message_start\ndata: {\"type\":\"message_start\"}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi\"}}\n\n\
data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"\"}}\n\n\
data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\" there\"}}\n\n\
data: {broken\n\n\
data: {\"type\":\"message_delta\",\"delta\":{\"text\":\"ignored\"},\"usage\":{\"input_tokens\":1,\"output_tokens\":2}}\n\n\
data: [DONE]\n";
    let m = server
        .mock("POST", "/messages")
        .match_body(Matcher::PartialJson(json!({"stream": true})))
        .with_body(sse)
        .create_async()
        .await;
    let s = anthropic(&server)
        .chat_stream(request("claude-x"))
        .await
        .unwrap();
    assert_eq!(collect(s).await, vec!["Hi", " there"]);
    m.assert_async().await;
}

#[tokio::test]
async fn anthropic_health_check() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/models")
        .match_header("x-api-key", "test-key")
        .match_header("anthropic-version", "2023-06-01")
        .with_body("{}")
        .create_async()
        .await;
    assert!(anthropic(&server).health_check().await.unwrap());
    m.assert_async().await;
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(401)
        .create_async()
        .await;
    assert_eq!(
        anthropic(&server).health_check().await.unwrap_err(),
        ProviderError::AuthError
    );
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(503)
        .create_async()
        .await;
    assert!(!anthropic(&server).health_check().await.unwrap());
}

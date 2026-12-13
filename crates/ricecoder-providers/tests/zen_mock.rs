//! Zen provider tests against a loopback mock server.

use futures::StreamExt;
use mockito::{Matcher, Server};
use ricecoder_providers::{
    models::{ChatRequest, FinishReason, Message},
    provider::Provider,
    ProviderError, ZenProvider,
};

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![Message {
            role: "user".to_string(),
            content: "hello".to_string(),
        }],
        temperature: Some(0.5),
        max_tokens: Some(64),
        stream: false,
    }
}

fn provider(server: &Server, key: Option<&str>) -> ZenProvider {
    ZenProvider::with_base_url(key.map(str::to_string), server.url()).unwrap()
}

const CHAT_BODY: &str = r#"{"choices":[{"message":{"role":"assistant","content":"hi there"},"finish_reason":"length"}],"usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5}}"#;

#[test]
fn identity_and_hardcoded_models() {
    let p = ZenProvider::new(None).unwrap();
    assert_eq!(p.id(), "zen");
    assert_eq!(p.name(), "OpenCode Zen");
    let models = p.models();
    assert!(models.iter().any(|m| m.id == "gpt-5-nano" && m.is_free));
    assert!(models
        .iter()
        .any(|m| m.id == "claude-sonnet-4-5" && !m.is_free));
    assert!(models.iter().all(|m| m.provider == "zen"));
}

#[test]
fn endpoint_selection_by_model_family() {
    let p = ZenProvider::new(Some("test-key".into())).unwrap();
    assert_eq!(p.endpoint_for_model("gpt-5.2"), "/responses");
    assert_eq!(p.endpoint_for_model("claude-sonnet-4"), "/messages");
    assert_eq!(p.endpoint_for_model("gemini-3-flash"), "/models");
    assert_eq!(p.endpoint_for_model("big-pickle"), "/chat/completions");
}

#[test]
fn count_tokens_validates_model() {
    let p = ZenProvider::new(None).unwrap();
    assert!(p.count_tokens("hello world", "gpt-5-nano").unwrap() > 0);
    assert_eq!(
        p.count_tokens("x", "nope"),
        Err(ProviderError::InvalidModel("nope".into()))
    );
}

#[tokio::test]
async fn chat_uses_api_models_and_converts_response() {
    let mut server = Server::new_async().await;
    let models = server
        .mock("GET", "/models")
        .match_header("authorization", "Bearer test-key")
        .with_body(
            r#"{"object":"list","data":[{"id":"custom-model","name":"Custom","context_window":1000,"capabilities":["Chat"],"pricing":{"input_cost_per_1k":1.5,"output_cost_per_1k":2.5},"is_free":true},{"id":"bare"}]}"#,
        )
        .create_async()
        .await;
    let chat = server
        .mock("POST", "/chat/completions")
        .match_header("authorization", "Bearer test-key")
        .match_header("content-type", "application/json")
        .match_body(Matcher::PartialJson(serde_json::json!({
            "model": "custom-model",
            "stream": false,
            "max_tokens": 64,
            "messages": [{"role": "user", "content": "hello"}]
        })))
        .with_body(CHAT_BODY)
        .create_async()
        .await;

    let p = provider(&server, Some("test-key"));
    let resp = p.chat(request("zen/custom-model")).await.unwrap();
    assert_eq!(resp.content, "hi there");
    assert_eq!(resp.model, "zen/custom-model");
    assert_eq!(resp.finish_reason, FinishReason::Length);
    assert_eq!(resp.usage.total_tokens, 5);
    assert_eq!(resp.usage.prompt_tokens, 3);

    // second call uses cached models: /models hit exactly once
    p.chat(request("bare")).await.unwrap_err();
    models.assert_async().await;
    chat.assert_async().await;
}

#[tokio::test]
async fn chat_falls_back_to_defaults_when_models_endpoint_fails() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(500)
        .create_async()
        .await;
    let chat = server
        .mock("POST", "/responses")
        .match_header("authorization", "Bearer public")
        .with_body(CHAT_BODY.replace("length", "stop"))
        .create_async()
        .await;
    let p = provider(&server, None);
    let resp = p.chat(request("gpt-5-nano")).await.unwrap();
    assert_eq!(resp.finish_reason, FinishReason::Stop);
    chat.assert_async().await;
}

#[tokio::test]
async fn chat_rejects_unknown_model() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(401)
        .create_async()
        .await;
    let p = provider(&server, Some("test-key"));
    assert_eq!(
        p.chat(request("prov/does-not-exist")).await.unwrap_err(),
        ProviderError::InvalidModel("prov/does-not-exist".into())
    );
}

#[tokio::test]
async fn chat_maps_http_errors() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(500)
        .create_async()
        .await;
    server
        .mock("POST", "/chat/completions")
        .with_status(401)
        .create_async()
        .await;
    let p = provider(&server, Some("test-key"));
    assert_eq!(
        p.chat(request("big-pickle")).await.unwrap_err(),
        ProviderError::AuthError
    );

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(500)
        .create_async()
        .await;
    server
        .mock("POST", "/chat/completions")
        .with_status(503)
        .create_async()
        .await;
    let p = provider(&server, Some("test-key"));
    match p.chat(request("big-pickle")).await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("503")),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn chat_without_choices_is_error() {
    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(500)
        .create_async()
        .await;
    server
        .mock("POST", "/chat/completions")
        .with_body(
            r#"{"choices":[],"usage":{"prompt_tokens":0,"completion_tokens":0,"total_tokens":0}}"#,
        )
        .create_async()
        .await;
    let p = provider(&server, None);
    assert_eq!(
        p.chat(request("big-pickle")).await.unwrap_err(),
        ProviderError::ProviderError("No content in response".into())
    );
}

#[tokio::test]
async fn chat_stream_parses_sse() {
    let mut server = Server::new_async().await;
    let sse = "\
: keepalive\n\
data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\
\n\
data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\
data: {\"choices\":[{\"delta\":{}}]}\n\
data: [DONE]\n";
    let m = server
        .mock("POST", "/chat/completions")
        .match_header("authorization", "Bearer test-key")
        .match_body(Matcher::PartialJson(serde_json::json!({"stream": true})))
        .with_body(sse)
        .create_async()
        .await;
    let p = provider(&server, Some("test-key"));
    let items: Vec<_> = p
        .chat_stream(request("big-pickle"))
        .await
        .unwrap()
        .collect()
        .await;
    let text: String = items
        .iter()
        .map(|r| r.as_ref().unwrap().content.clone())
        .collect();
    assert_eq!(text, "Hello");
    assert_eq!(items.len(), 2);
    m.assert_async().await;
}

#[tokio::test]
async fn chat_stream_bad_chunk_yields_parse_error_and_http_errors_map() {
    let mut server = Server::new_async().await;
    server
        .mock("POST", "/chat/completions")
        .with_body("data: {not json}\n")
        .create_async()
        .await;
    let p = provider(&server, None);
    let items: Vec<_> = p
        .chat_stream(request("zen/big-pickle"))
        .await
        .unwrap()
        .collect()
        .await;
    assert!(matches!(items[0], Err(ProviderError::ParseError(_))));

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/chat/completions")
        .with_status(401)
        .create_async()
        .await;
    let p = provider(&server, None);
    assert_eq!(
        p.chat_stream(request("big-pickle")).await.err().unwrap(),
        ProviderError::AuthError
    );

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/chat/completions")
        .with_status(400)
        .create_async()
        .await;
    let p = provider(&server, None);
    assert!(matches!(
        p.chat_stream(request("big-pickle")).await.err().unwrap(),
        ProviderError::ProviderError(_)
    ));
}

#[tokio::test]
async fn health_check_statuses_and_cache() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/models")
        .match_header("authorization", "Bearer test-key")
        .with_status(200)
        .with_body("{}")
        .expect(1)
        .create_async()
        .await;
    let p = provider(&server, Some("test-key"));
    assert!(p.health_check().await.unwrap());
    assert!(p.health_check().await.unwrap());
    m.assert_async().await;

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(401)
        .create_async()
        .await;
    let p = provider(&server, None);
    assert_eq!(
        p.health_check().await.unwrap_err(),
        ProviderError::AuthError
    );

    let mut server = Server::new_async().await;
    server
        .mock("GET", "/models")
        .with_status(500)
        .create_async()
        .await;
    let p = provider(&server, None);
    assert!(!p.health_check().await.unwrap());
}

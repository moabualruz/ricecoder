//! Qwen provider (OpenAI-compatible) against a loopback mock server.

mod common;

use common::{model, request};
use futures::StreamExt;
use mockito::{Matcher, Server};
use ricecoder_providers::{
    models::FinishReason, provider::Provider, providers::QwenProvider, ProviderError,
};
use serde_json::json;

fn qwen(server: &Server) -> QwenProvider {
    QwenProvider::with_base_url(
        "test-key".into(),
        format!("{}/v1/chat/completions", server.url()),
        vec![model("qwen-x", "qwen")],
    )
    .unwrap()
}

fn ok_body(content: &str, finish: &str) -> String {
    json!({
        "choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": finish}],
        "usage": {"prompt_tokens": 4, "completion_tokens": 6}
    }).to_string()
}

#[test]
fn constructors_and_info() {
    assert!(matches!(
        QwenProvider::with_base_url(String::new(), "http://x".into(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    let p = QwenProvider::dashscope_intl("test-key".into(), vec![model("q", "qwen")]).unwrap();
    assert_eq!((p.id(), p.name()), ("qwen", "Qwen"));
    assert_eq!(p.models().len(), 1);
    assert!(p.count_tokens("hello world", "q").unwrap() > 0);
    QwenProvider::dashscope_cn("test-key".into(), vec![]).unwrap();
    QwenProvider::local("http://localhost:1/v1/chat/completions".into(), vec![]).unwrap();
    for ctor in [
        QwenProvider::dashscope_intl_with_default_models("test-key".into()),
        QwenProvider::dashscope_cn_with_default_models("test-key".into()),
        QwenProvider::local_with_default_models("http://localhost:1".into()),
    ] {
        assert_eq!(
            ctor.unwrap().models().len(),
            ricecoder_providers::global_registry()
                .get_provider_models("qwen")
                .len()
        );
    }
    QwenProvider::dashscope_intl("test-key".into(), vec![])
        .unwrap()
        .with_default_model("m".into())
        .with_thinking(true)
        .with_thinking_budget(10);
}

#[tokio::test]
async fn chat_sends_bearer_and_maps_response() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/v1/chat/completions")
        .match_header("authorization", "Bearer test-key")
        .match_body(Matcher::PartialJson(json!({
            "model": "qwen-x", "stream": false, "messages": [{"role": "user", "content": "hi"}]
        })))
        .with_body(ok_body("answer", "length"))
        .create_async()
        .await;
    let r = qwen(&server).chat(request("qwen-x")).await.unwrap();
    assert_eq!(
        (r.content.as_str(), r.finish_reason),
        ("answer", FinishReason::Length)
    );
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
async fn local_deployment_sends_no_authorization_header() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/chat")
        .match_header("authorization", Matcher::Missing)
        .with_body(ok_body("local", "stop"))
        .create_async()
        .await;
    let p = QwenProvider::local(format!("{}/chat", server.url()), vec![]).unwrap();
    assert_eq!(p.chat(request("any")).await.unwrap().content, "local");
    m.assert_async().await;

    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/models")
        .match_header("authorization", Matcher::Missing)
        .create_async()
        .await;
    let p = QwenProvider::local(format!("{}/chat/completions", server.url()), vec![]).unwrap();
    assert!(p.health_check().await.unwrap());
    m.assert_async().await;
}

#[tokio::test]
async fn thinking_mode_adds_system_prompt_and_strips_think_blocks() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/v1/chat/completions")
        .match_body(Matcher::PartialJson(json!({
            "messages": [
                {"role": "system", "content": "You have thinking mode enabled. Use <think></think> tags to show your reasoning. Budget: 99 tokens."},
                {"role": "user", "content": "hi"}
            ]
        })))
        .with_body(ok_body("before <think>secret reasoning</think> after", "stop"))
        .create_async()
        .await;
    let p = qwen(&server).with_thinking(true).with_thinking_budget(99);
    let r = p.chat(request("qwen-x")).await.unwrap();
    assert_eq!(r.content, "beforeafter");
    m.assert_async().await;

    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/v1/chat/completions")
        .match_body(Matcher::Regex("before your final answer".into()))
        .with_body(ok_body("no tags here", "stop"))
        .create_async()
        .await;
    let r = qwen(&server)
        .with_thinking(true)
        .chat(request("qwen-x"))
        .await
        .unwrap();
    assert_eq!(r.content, "no tags here");
    m.assert_async().await;

    // unterminated think block is left intact
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(ok_body("<think>open", "stop"))
        .create_async()
        .await;
    assert_eq!(
        qwen(&server)
            .with_thinking(true)
            .chat(request("qwen-x"))
            .await
            .unwrap()
            .content,
        "<think>open"
    );

    // thinking disabled: content untouched
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(ok_body("a <think>b</think> c", "stop"))
        .create_async()
        .await;
    assert_eq!(
        qwen(&server).chat(request("qwen-x")).await.unwrap().content,
        "a <think>b</think> c"
    );
}

#[tokio::test]
async fn chat_error_mapping() {
    for (status, expected) in [
        (401usize, ProviderError::AuthError),
        (429, ProviderError::RateLimited(60)),
    ] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", Matcher::Any)
            .with_status(status)
            .expect(2)
            .create_async()
            .await;
        let p = qwen(&server);
        assert_eq!(p.chat(request("qwen-x")).await.unwrap_err(), expected);
        assert_eq!(
            p.chat_stream(request("qwen-x")).await.err().unwrap(),
            expected
        );
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_status(500)
        .expect(2)
        .create_async()
        .await;
    let p = qwen(&server);
    assert!(
        matches!(p.chat(request("qwen-x")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("500"))
    );
    assert!(matches!(
        p.chat_stream(request("qwen-x")).await.err().unwrap(),
        ProviderError::ProviderError(_)
    ));

    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(
            json!({"choices": [], "usage": {"prompt_tokens": 0, "completion_tokens": 0}})
                .to_string(),
        )
        .create_async()
        .await;
    assert_eq!(
        qwen(&server).chat(request("qwen-x")).await.unwrap_err(),
        ProviderError::ProviderError("No choices in response".into())
    );
    let dead =
        QwenProvider::with_base_url("test-key".into(), "http://127.0.0.1:1/x".into(), vec![])
            .unwrap();
    assert!(matches!(
        dead.chat(request("m")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
}

#[tokio::test]
async fn stream_parses_sse_with_thinking_prompt() {
    let mut server = Server::new_async().await;
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"\"}}]}\n\n\
data: oops\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\n\
data: [DONE]\n";
    let m = server
        .mock("POST", "/v1/chat/completions")
        .match_body(Matcher::PartialJson(
            json!({"stream": true, "messages": [{"role": "system"}, {"role": "user"}]}),
        ))
        .with_body(sse)
        .create_async()
        .await;
    let p = qwen(&server).with_thinking(true).with_thinking_budget(5);
    let parts: Vec<String> = p
        .chat_stream(request("qwen-x"))
        .await
        .unwrap()
        .map(|r| r.unwrap().content)
        .collect()
        .await;
    assert_eq!(parts, ["Hel", "lo"]);
    m.assert_async().await;

    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/v1/chat/completions")
        .match_body(Matcher::Regex("for reasoning\\.\"".into()))
        .with_body("data: [DONE]\n")
        .create_async()
        .await;
    let parts: Vec<_> = qwen(&server)
        .with_thinking(true)
        .chat_stream(request("qwen-x"))
        .await
        .unwrap()
        .collect()
        .await;
    assert!(parts.is_empty());
    m.assert_async().await;
}

#[tokio::test]
async fn health_check_statuses() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/v1/models")
        .match_header("authorization", "Bearer test-key")
        .create_async()
        .await;
    assert!(qwen(&server).health_check().await.unwrap());
    m.assert_async().await;

    let mut server = Server::new_async().await;
    server
        .mock("GET", Matcher::Any)
        .with_status(401)
        .create_async()
        .await;
    assert_eq!(
        qwen(&server).health_check().await.unwrap_err(),
        ProviderError::AuthError
    );
    let mut server = Server::new_async().await;
    server
        .mock("GET", Matcher::Any)
        .with_status(503)
        .create_async()
        .await;
    assert!(!qwen(&server).health_check().await.unwrap());
    let dead = QwenProvider::with_base_url(
        "test-key".into(),
        "http://127.0.0.1:1/chat/completions".into(),
        vec![],
    )
    .unwrap();
    assert!(!dead.health_check().await.unwrap());
}

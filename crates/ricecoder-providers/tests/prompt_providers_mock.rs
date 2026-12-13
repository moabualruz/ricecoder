//! Cohere, Together AI and Replicate providers against a loopback mock server.

use mockito::{Matcher, Server};
use ricecoder_providers::{
    models::{ChatRequest, FinishReason, Message},
    provider::Provider,
    providers::{CohereProvider, ReplicateProvider, TogetherProvider},
    ProviderError,
};
use serde_json::json;

fn request(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.to_string(),
        messages: vec![
            Message {
                role: "system".into(),
                content: "sys".into(),
            },
            Message {
                role: "user".into(),
                content: "hello".into(),
            },
        ],
        temperature: Some(0.3),
        max_tokens: Some(90),
        stream: false,
    }
}

fn no_stream_err(e: Option<ProviderError>) {
    assert!(
        matches!(e, Some(ProviderError::ProviderError(m)) if m.contains("not yet implemented"))
    );
}

// ---------------- Cohere ----------------

fn cohere(server: &Server) -> CohereProvider {
    CohereProvider::new("test-key".into(), vec![])
        .unwrap()
        .with_base_url(format!("{}/", server.url()))
}

#[test]
fn cohere_construction_and_info() {
    assert!(matches!(
        CohereProvider::new(String::new(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    let p = CohereProvider::with_default_models("test-key".into()).unwrap();
    assert_eq!((p.id(), p.name()), ("cohere", "Cohere"));
    assert_eq!(
        p.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("cohere")
            .len()
    );
    assert_eq!(p.count_tokens("12345678", "m").unwrap(), 2);
}

#[tokio::test]
async fn cohere_chat_roundtrip_and_errors() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/generate")
        .match_header("authorization", "Bearer test-key")
        .match_body(Matcher::PartialJson(json!({
            "prompt": "system: sys\nuser: hello", "model": "command", "max_tokens": 90, "num_generations": 1
        })))
        .with_body(json!({
            "generations": [{"text": "cohere out", "finish_reason": "MAX_TOKENS"}],
            "meta": {"billed_units": {"input_tokens": 6, "output_tokens": 9}}
        }).to_string())
        .create_async()
        .await;
    let p = cohere(&server);
    let r = p.chat(request("command")).await.unwrap();
    assert_eq!(r.content, "cohere out");
    assert_eq!(r.finish_reason, FinishReason::Length);
    assert_eq!(
        (
            r.usage.prompt_tokens,
            r.usage.completion_tokens,
            r.usage.total_tokens
        ),
        (6, 9, 15)
    );
    m.assert_async().await;
    no_stream_err(p.chat_stream(request("command")).await.err());
    assert!(p.health_check().await.unwrap());

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/generate")
        .with_body(json!({"generations": [{"text": "t"}], "meta": {"billed_units": {"input_tokens": 0, "output_tokens": 0}}}).to_string())
        .create_async()
        .await;
    assert_eq!(
        cohere(&server)
            .chat(request("c"))
            .await
            .unwrap()
            .finish_reason,
        FinishReason::Stop
    );

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/generate")
        .with_body(json!({"generations": [], "meta": {"billed_units": {"input_tokens": 0, "output_tokens": 0}}}).to_string())
        .create_async()
        .await;
    assert_eq!(
        cohere(&server).chat(request("c")).await.unwrap_err(),
        ProviderError::ProviderError("No content in Cohere response".into())
    );

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/generate")
        .with_status(400)
        .with_body("bad")
        .create_async()
        .await;
    assert!(
        matches!(cohere(&server).chat(request("c")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("400") && m.contains("bad"))
    );

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/generate")
        .with_body("{")
        .create_async()
        .await;
    assert!(matches!(
        cohere(&server).chat(request("c")).await.unwrap_err(),
        ProviderError::ParseError(_)
    ));

    let dead = CohereProvider::new("test-key".into(), vec![])
        .unwrap()
        .with_base_url("http://127.0.0.1:1");
    assert!(matches!(
        dead.chat(request("c")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
}

// ---------------- Together ----------------

fn together(server: &Server) -> TogetherProvider {
    TogetherProvider::new("test-key".into(), vec![])
        .unwrap()
        .with_base_url(server.url())
}

#[test]
fn together_construction_and_info() {
    assert!(matches!(
        TogetherProvider::new(String::new(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    let p = TogetherProvider::with_default_models("test-key".into()).unwrap();
    assert_eq!((p.id(), p.name()), ("together", "Together AI"));
    assert_eq!(
        p.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("together")
            .len()
    );
    assert!(p.count_tokens("hello world", "m").unwrap() > 0);
}

#[tokio::test]
async fn together_chat_roundtrip_defaults_and_errors() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/inference")
        .match_header("authorization", "Bearer test-key")
        .match_body(Matcher::PartialJson(json!({
            "prompt": "system: sys\nuser: hello", "model": "tg", "max_tokens": 512, "temperature": 0.7
        })))
        .with_body(json!({
            "choices": [{"text": "together out", "finish_reason": "length"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 2, "total_tokens": 3}
        }).to_string())
        .create_async()
        .await;
    let p = together(&server);
    let mut req = request("tg");
    req.max_tokens = None;
    req.temperature = None;
    let r = p.chat(req).await.unwrap();
    assert_eq!(
        (r.content.as_str(), r.finish_reason, r.usage.total_tokens),
        ("together out", FinishReason::Length, 3)
    );
    m.assert_async().await;
    no_stream_err(p.chat_stream(request("tg")).await.err());
    assert!(p.health_check().await.unwrap());

    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/inference")
        .match_body(Matcher::PartialJson(json!({"max_tokens": 90})))
        .with_body(json!({"choices": [{"text": "t", "finish_reason": "stop"}], "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}}).to_string())
        .create_async()
        .await;
    assert_eq!(
        together(&server)
            .chat(request("tg"))
            .await
            .unwrap()
            .finish_reason,
        FinishReason::Stop
    );
    m.assert_async().await;

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/inference")
        .with_body(json!({"choices": [{"finish_reason": "stop"}], "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}}).to_string())
        .create_async()
        .await;
    assert_eq!(
        together(&server).chat(request("tg")).await.unwrap_err(),
        ProviderError::ProviderError("No content in Together AI response".into())
    );

    let mut server = Server::new_async().await;
    server
        .mock("POST", "/inference")
        .with_status(500)
        .with_body("boom")
        .create_async()
        .await;
    assert!(
        matches!(together(&server).chat(request("tg")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("500") && m.contains("boom"))
    );
    let mut server = Server::new_async().await;
    server
        .mock("POST", "/inference")
        .with_body("x")
        .create_async()
        .await;
    assert!(matches!(
        together(&server).chat(request("tg")).await.unwrap_err(),
        ProviderError::ParseError(_)
    ));
    let dead = TogetherProvider::new("test-key".into(), vec![])
        .unwrap()
        .with_base_url("http://127.0.0.1:1");
    assert!(matches!(
        dead.chat(request("tg")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
}

// ---------------- Replicate ----------------

fn replicate(server: &Server) -> ReplicateProvider {
    ReplicateProvider::new("test-key".into(), vec![])
        .unwrap()
        .with_base_url(server.url())
}

#[test]
fn replicate_construction_and_info() {
    assert!(matches!(
        ReplicateProvider::new(String::new(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    let p = ReplicateProvider::with_default_models("test-key".into()).unwrap();
    assert_eq!((p.id(), p.name()), ("replicate", "Replicate"));
    assert_eq!(
        p.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("replicate")
            .len()
    );
    assert_eq!(p.count_tokens("abcdefgh", "m").unwrap(), 2);
}

#[tokio::test]
async fn replicate_chat_roundtrip_and_errors() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/models/meta/llama/predictions")
        .match_header("authorization", "Token test-key")
        .match_body(Matcher::PartialJson(json!({
            "input": {"prompt": "system: sys\nuser: hello", "max_new_tokens": 90}
        })))
        .with_body(json!({"output": ["12345678", "ignored"]}).to_string())
        .create_async()
        .await;
    let p = replicate(&server);
    let r = p.chat(request("meta/llama")).await.unwrap();
    assert_eq!(r.content, "12345678");
    assert_eq!(r.model, "meta/llama");
    assert_eq!(r.finish_reason, FinishReason::Stop);
    assert_eq!((r.usage.prompt_tokens, r.usage.total_tokens), (0, 2));
    m.assert_async().await;
    no_stream_err(p.chat_stream(request("m")).await.err());
    assert!(p.health_check().await.unwrap());

    for body in [json!({"output": null}), json!({"output": []})] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", Matcher::Any)
            .with_body(body.to_string())
            .create_async()
            .await;
        assert_eq!(
            replicate(&server).chat(request("a/b")).await.unwrap_err(),
            ProviderError::ProviderError("No content in Replicate response".into())
        );
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_status(422)
        .with_body("invalid")
        .create_async()
        .await;
    assert!(
        matches!(replicate(&server).chat(request("a/b")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("422") && m.contains("invalid"))
    );
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body("zzz")
        .create_async()
        .await;
    assert!(matches!(
        replicate(&server).chat(request("a/b")).await.unwrap_err(),
        ProviderError::ParseError(_)
    ));
    let dead = ReplicateProvider::new("test-key".into(), vec![])
        .unwrap()
        .with_base_url("http://127.0.0.1:1");
    assert!(matches!(
        dead.chat(request("a/b")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
}

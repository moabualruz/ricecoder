//! Azure OpenAI, Google Gemini and GCP Vertex providers against a loopback mock server.

use mockito::{Matcher, Server};
use ricecoder_providers::{
    models::{Capability, ChatRequest, FinishReason, Message, ModelInfo},
    provider::Provider,
    providers::{AzureOpenAiProvider, GcpVertexProvider, GoogleProvider},
    ProviderError,
};
use serde_json::json;

fn model(id: &str) -> ModelInfo {
    ModelInfo {
        id: id.to_string(),
        name: id.to_string(),
        provider: "p".to_string(),
        context_window: 1000,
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
                content: "sys".into(),
            },
            Message {
                role: "user".into(),
                content: "hello".into(),
            },
            Message {
                role: "tool".into(),
                content: "odd".into(),
            },
        ],
        temperature: Some(0.5),
        max_tokens: Some(50),
        stream: false,
    }
}

// ---------------- Azure ----------------

fn azure(base: String) -> AzureOpenAiProvider {
    AzureOpenAiProvider::new("test-key".into(), base, "dep".into(), "2024-02-01".into()).unwrap()
}

#[test]
fn azure_validation_and_static_info() {
    let ok = |k: &str, b: &str, d: &str| {
        AzureOpenAiProvider::new(k.into(), b.into(), d.into(), "v".into()).err()
    };
    assert!(
        matches!(ok("", "http://x", "d"), Some(ProviderError::ConfigError(m)) if m.contains("key"))
    );
    assert!(
        matches!(ok("k", "", "d"), Some(ProviderError::ConfigError(m)) if m.contains("base URL"))
    );
    assert!(
        matches!(ok("k", "http://x", ""), Some(ProviderError::ConfigError(m)) if m.contains("deployment"))
    );
    let p = azure("http://x".into());
    assert_eq!((p.id(), p.name()), ("azure-openai", "Azure OpenAI"));
    let ids: Vec<_> = p.models().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["dep-gpt-4", "dep-gpt-4-turbo", "dep-gpt-35-turbo"]);
    assert!(p.count_tokens("hello there", "dep-gpt-4").unwrap() > 0);
}

#[tokio::test]
async fn azure_chat_url_headers_body_and_response() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/openai/deployments/dep/chat/completions")
        .match_query(Matcher::UrlEncoded("api-version".into(), "2024-02-01".into()))
        .match_header("api-key", "test-key")
        .match_body(Matcher::PartialJson(json!({
            "model": "dep-gpt-4", "max_tokens": 50, "stream": false,
            "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "hello"},
                {"role": "user", "content": "odd"}
            ]
        })))
        .with_body(json!({
            "choices": [{"message": {"role": "assistant", "content": "azure says"}, "finish_reason": "content_filter"}],
            "usage": {"prompt_tokens": 2, "completion_tokens": 3, "total_tokens": 5}
        }).to_string())
        .create_async()
        .await;
    // trailing slash in base URL is trimmed
    let p = azure(format!("{}/", server.url()));
    let r = p.chat(request("dep-gpt-4")).await.unwrap();
    assert_eq!(r.content, "azure says");
    assert_eq!(r.finish_reason, FinishReason::Error);
    assert_eq!(r.usage.total_tokens, 5);
    m.assert_async().await;
}

#[tokio::test]
async fn azure_finish_reasons_and_errors() {
    for (raw, expected) in [
        ("length", FinishReason::Length),
        ("stop", FinishReason::Stop),
        ("x", FinishReason::Stop),
    ] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", Matcher::Any)
            .with_body(json!({
                "choices": [{"message": {"role": "assistant", "content": "c"}, "finish_reason": raw}],
                "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}
            }).to_string())
            .create_async()
            .await;
        assert_eq!(
            azure(server.url())
                .chat(request("m"))
                .await
                .unwrap()
                .finish_reason,
            expected
        );
    }

    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_status(429)
        .with_body("slow down")
        .create_async()
        .await;
    match azure(server.url()).chat(request("m")).await.unwrap_err() {
        ProviderError::ProviderError(m) => assert!(m.contains("429") && m.contains("slow down")),
        e => panic!("{e:?}"),
    }

    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body("nope")
        .create_async()
        .await;
    assert!(matches!(
        azure(server.url()).chat(request("m")).await.unwrap_err(),
        ProviderError::ParseError(_)
    ));

    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(json!({"choices": [], "usage": {"prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0}}).to_string())
        .create_async()
        .await;
    assert_eq!(
        azure(server.url()).chat(request("m")).await.unwrap_err(),
        ProviderError::ProviderError("No content in response".into())
    );

    let p = azure("http://127.0.0.1:1".into());
    assert!(matches!(
        p.chat(request("m")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
    assert!(
        matches!(p.chat_stream(request("m")).await.err().unwrap(), ProviderError::ProviderError(m) if m.contains("not yet implemented"))
    );
    assert!(p.health_check().await.unwrap());
}

// ---------------- Google ----------------

fn google(server: &Server) -> GoogleProvider {
    GoogleProvider::with_base_url(
        "test-key".into(),
        format!("{}/v1beta/models/gem", server.url()),
        vec![model("gem")],
    )
    .unwrap()
}

#[test]
fn google_construction_and_info() {
    assert!(matches!(
        GoogleProvider::new(String::new(), vec![]),
        Err(ProviderError::ConfigError(_))
    ));
    assert!(GoogleProvider::with_base_url(String::new(), "http://x".into(), vec![]).is_err());
    let p = GoogleProvider::new("test-key".into(), vec![model("gem")]).unwrap();
    assert_eq!((p.id(), p.name()), ("google", "Google"));
    assert!(p.count_tokens("hello", "gem").unwrap() > 0);
    assert_eq!(
        p.count_tokens("x", "z"),
        Err(ProviderError::InvalidModel("z".into()))
    );
    let d = GoogleProvider::with_default_models("test-key".into()).unwrap();
    assert_eq!(
        d.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("google")
            .len()
    );
}

#[tokio::test]
async fn google_chat_request_shape_and_response() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/v1beta/models/gem:generateContent")
        .match_query(Matcher::UrlEncoded("key".into(), "test-key".into()))
        .match_body(Matcher::PartialJson(json!({
            "contents": [{"role": "user", "parts": [{"text": "sys"}, {"text": "hello"}, {"text": "odd"}]}],
            "generation_config": {"temperature": 0.5, "max_output_tokens": 50}
        })))
        .with_body(json!({
            "candidates": [{"content": {"role": "model", "parts": [{"text": "gemini says"}]}, "finish_reason": "MAX_TOKENS"}],
            "usage_metadata": {"prompt_token_count": 3, "candidates_token_count": 4, "total_token_count": 7}
        }).to_string())
        .create_async()
        .await;
    let r = google(&server).chat(request("gem")).await.unwrap();
    assert_eq!(r.content, "gemini says");
    assert_eq!(r.finish_reason, FinishReason::Length);
    assert_eq!(
        (
            r.usage.prompt_tokens,
            r.usage.completion_tokens,
            r.usage.total_tokens
        ),
        (3, 4, 7)
    );
    m.assert_async().await;
}

#[tokio::test]
async fn google_defaults_when_metadata_missing() {
    for (reason, expected) in [
        (Some("ERROR"), FinishReason::Error),
        (Some("STOP"), FinishReason::Stop),
        (Some("OTHER"), FinishReason::Stop),
        (None, FinishReason::Stop),
    ] {
        let mut server = Server::new_async().await;
        let mut cand = json!({"content": {"role": "model", "parts": [{"text": "t"}]}});
        if let Some(r) = reason {
            cand["finish_reason"] = json!(r);
        }
        server
            .mock("POST", Matcher::Any)
            .with_body(json!({"candidates": [cand]}).to_string())
            .create_async()
            .await;
        let r = google(&server).chat(request("gem")).await.unwrap();
        assert_eq!(r.finish_reason, expected);
        assert_eq!(r.usage.total_tokens, 0);
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(r#"{"candidates":[]}"#)
        .create_async()
        .await;
    assert_eq!(
        google(&server).chat(request("gem")).await.unwrap_err(),
        ProviderError::ProviderError("No content in response".into())
    );
}

#[tokio::test]
async fn google_error_mapping_and_health() {
    for (status, expected) in [
        (401usize, ProviderError::AuthError),
        (403, ProviderError::AuthError),
        (429, ProviderError::RateLimited(60)),
    ] {
        let mut server = Server::new_async().await;
        server
            .mock("POST", Matcher::Any)
            .with_status(status)
            .create_async()
            .await;
        assert_eq!(
            google(&server).chat(request("gem")).await.unwrap_err(),
            expected
        );
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_status(500)
        .create_async()
        .await;
    assert!(
        matches!(google(&server).chat(request("gem")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("500"))
    );
    let p = google(&server);
    assert_eq!(
        p.chat(request("x")).await.unwrap_err(),
        ProviderError::InvalidModel("x".into())
    );
    assert!(
        matches!(p.chat_stream(request("gem")).await.err().unwrap(), ProviderError::ProviderError(m) if m.contains("not yet implemented"))
    );

    let mut server = Server::new_async().await;
    let m = server
        .mock("GET", "/v1beta/models/gem")
        .match_query(Matcher::UrlEncoded("key".into(), "test-key".into()))
        .with_body("{}")
        .create_async()
        .await;
    assert!(google(&server).health_check().await.unwrap());
    m.assert_async().await;
    for (status, want) in [(403usize, None), (500, Some(false))] {
        let mut server = Server::new_async().await;
        server
            .mock("GET", Matcher::Any)
            .with_status(status)
            .create_async()
            .await;
        match (google(&server).health_check().await, want) {
            (Ok(v), Some(w)) => assert_eq!(v, w),
            (Err(e), None) => assert_eq!(e, ProviderError::AuthError),
            other => panic!("{other:?}"),
        }
    }
}

// ---------------- Vertex ----------------

fn vertex(server: &Server) -> GcpVertexProvider {
    GcpVertexProvider::new(
        "proj".into(),
        "us-east1".into(),
        "test-token".into(),
        vec![model("gemini-pro")],
    )
    .unwrap()
    .with_endpoint(server.url())
}

#[test]
fn vertex_validation_and_info() {
    let e = |p: &str, l: &str, t: &str| {
        GcpVertexProvider::new(p.into(), l.into(), t.into(), vec![]).err()
    };
    assert!(
        matches!(e("", "l", "t"), Some(ProviderError::ConfigError(m)) if m.contains("project"))
    );
    assert!(
        matches!(e("p", "", "t"), Some(ProviderError::ConfigError(m)) if m.contains("location"))
    );
    assert!(matches!(e("p", "l", ""), Some(ProviderError::ConfigError(m)) if m.contains("token")));
    let p = GcpVertexProvider::with_default_models("p".into(), "l".into(), "t".into()).unwrap();
    assert_eq!((p.id(), p.name()), ("gcp-vertex", "Google Cloud Vertex AI"));
    assert_eq!(
        p.models().len(),
        ricecoder_providers::global_registry()
            .get_provider_models("gcp_vertex")
            .len()
    );
    assert!(p.count_tokens("some words here", "gemini-pro").unwrap() > 0);
}

#[tokio::test]
async fn vertex_gemini_chat_roundtrip() {
    let mut server = Server::new_async().await;
    let m = server
        .mock("POST", "/v1/projects/proj/locations/us-east1/publishers/google/models/gemini-pro:generateContent")
        .match_header("authorization", "Bearer test-token")
        .match_body(Matcher::PartialJson(json!({
            "contents": [{"role": "user", "parts": [{"text": "sys\nhello\nodd"}]}],
            "generation_config": {"temperature": 0.5, "max_output_tokens": 50, "top_p": 0.8, "top_k": 10}
        })))
        .with_body(json!({
            "candidates": [{"content": {"role": "model", "parts": [{"text": "12345678"}]}, "finish_reason": "SAFETY"}]
        }).to_string())
        .create_async()
        .await;
    let r = vertex(&server).chat(request("gemini-pro")).await.unwrap();
    assert_eq!(r.content, "12345678");
    assert_eq!(r.finish_reason, FinishReason::Error);
    assert_eq!(
        (
            r.usage.prompt_tokens,
            r.usage.completion_tokens,
            r.usage.total_tokens
        ),
        (0, 2, 2)
    );
    m.assert_async().await;
}

#[tokio::test]
async fn vertex_errors_and_unsupported() {
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_status(403)
        .with_body("denied")
        .create_async()
        .await;
    match vertex(&server)
        .chat(request("gemini-pro"))
        .await
        .unwrap_err()
    {
        ProviderError::ProviderError(m) => assert!(m.contains("403") && m.contains("denied")),
        e => panic!("{e:?}"),
    }
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body("???")
        .create_async()
        .await;
    assert!(matches!(
        vertex(&server)
            .chat(request("gemini-pro"))
            .await
            .unwrap_err(),
        ProviderError::ParseError(_)
    ));
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(r#"{"candidates":[]}"#)
        .create_async()
        .await;
    assert_eq!(
        vertex(&server)
            .chat(request("gemini-pro"))
            .await
            .unwrap_err(),
        ProviderError::ProviderError("No content in Gemini response".into())
    );
    let p = vertex(&server);
    assert!(
        matches!(p.chat(request("palm")).await.unwrap_err(), ProviderError::ProviderError(m) if m.contains("not supported"))
    );
    assert!(
        matches!(p.chat_stream(request("gemini-pro")).await.err().unwrap(), ProviderError::ProviderError(m) if m.contains("not yet implemented"))
    );
    assert!(p.health_check().await.unwrap());
    let dead = GcpVertexProvider::new("p".into(), "l".into(), "t".into(), vec![])
        .unwrap()
        .with_endpoint("http://127.0.0.1:1/");
    assert!(matches!(
        dead.chat(request("gemini-1")).await.unwrap_err(),
        ProviderError::NetworkError(_)
    ));
}

// Real Google APIs answer in camelCase (finishReason, usageMetadata, ...).

#[tokio::test]
async fn google_parses_camel_case_response_fields() {
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(json!({
            "candidates": [{"content": {"role": "model", "parts": [{"text": "x"}]}, "finishReason": "MAX_TOKENS"}],
            "usageMetadata": {"promptTokenCount": 3, "candidatesTokenCount": 4, "totalTokenCount": 7}
        }).to_string())
        .create_async()
        .await;
    let r = google(&server).chat(request("gem")).await.unwrap();
    assert_eq!(r.finish_reason, FinishReason::Length);
    assert_eq!(
        (
            r.usage.prompt_tokens,
            r.usage.completion_tokens,
            r.usage.total_tokens
        ),
        (3, 4, 7)
    );
}

#[tokio::test]
async fn vertex_parses_camel_case_finish_reason() {
    let mut server = Server::new_async().await;
    server
        .mock("POST", Matcher::Any)
        .with_body(json!({
            "candidates": [{"content": {"role": "model", "parts": [{"text": "x"}]}, "finishReason": "MAX_TOKENS"}]
        }).to_string())
        .create_async()
        .await;
    let r = vertex(&server).chat(request("gemini-pro")).await.unwrap();
    assert_eq!(r.finish_reason, FinishReason::Length);
}

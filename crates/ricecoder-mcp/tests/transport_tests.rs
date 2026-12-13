mod common;

use std::collections::HashMap;

use common::spawn_http_server;
use ricecoder_mcp::{
    error::Error,
    transport::{
        HTTPAuthConfig, HTTPAuthType, HTTPConfig, HTTPTransport, MCPMessage, MCPNotification,
        MCPRequest, MCPResponse, MCPTransport, SSEConfig, SSETransport, StdioConfig,
        StdioTransport, TransportConfig, TransportFactory, TransportType,
    },
};
use serde_json::json;

fn request(method: &str) -> MCPMessage {
    MCPMessage::Request(MCPRequest {
        id: "1".into(),
        method: method.into(),
        params: json!({"a": 1}),
    })
}

#[test]
fn message_serializes_with_type_tag() {
    let v = serde_json::to_value(request("tools/list")).unwrap();
    assert_eq!(v["type"], "request");
    assert_eq!(v["data"]["method"], "tools/list");
    let back: MCPMessage = serde_json::from_value(v).unwrap();
    assert!(matches!(back, MCPMessage::Request(r) if r.id == "1"));
}

#[tokio::test]
async fn http_request_posts_params_to_method_path() {
    let (url, mut rx) = spawn_http_server(200, "application/json", "{}").await;
    let t = HTTPTransport::new(&format!("{}/", url));
    t.send(&request("tools/call")).await.unwrap();
    let got = rx.recv().await.unwrap();
    assert_eq!(got.request_line, "POST /tools/call HTTP/1.1");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&got.body).unwrap(),
        json!({"a": 1})
    );
}

#[tokio::test]
async fn http_error_status_maps_to_server_error() {
    let (url, _rx) = spawn_http_server(500, "text/plain", "boom").await;
    let t = HTTPTransport::new(&url);
    let err = t.send(&request("x")).await.unwrap_err();
    match err {
        Error::ServerError(m) => {
            assert!(m.contains("500"));
            assert!(m.contains("boom"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn http_notification_posts_to_notify_path_and_tolerates_failure_status() {
    let (url, mut rx) = spawn_http_server(404, "text/plain", "no").await;
    let t = HTTPTransport::new(&url);
    let n = MCPMessage::Notification(MCPNotification {
        method: "ping".into(),
        params: json!({"k": "v"}),
    });
    t.send(&n).await.unwrap();
    let got = rx.recv().await.unwrap();
    assert_eq!(got.request_line, "POST /notify/ping HTTP/1.1");
}

#[tokio::test]
async fn http_rejects_response_messages_and_receive() {
    let t = HTTPTransport::new("http://127.0.0.1:1");
    let resp = MCPMessage::Response(MCPResponse {
        id: "1".into(),
        result: json!(null),
    });
    assert!(matches!(
        t.send(&resp).await,
        Err(Error::ValidationError(_))
    ));
    assert!(matches!(t.receive().await, Err(Error::ValidationError(_))));
    assert!(t.close().await.is_ok());
}

#[tokio::test]
async fn http_connection_failure_maps_to_connection_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let t = HTTPTransport::new(&format!("http://127.0.0.1:{port}"));
    assert!(matches!(
        t.send(&request("x")).await,
        Err(Error::ConnectionError(_))
    ));
    assert!(!t.is_connected().await);
}

#[tokio::test]
async fn http_is_connected_uses_health_endpoint() {
    let (url, mut rx) = spawn_http_server(200, "text/plain", "ok").await;
    let t = HTTPTransport::with_client(&url, reqwest::Client::new());
    assert!(t.is_connected().await);
    assert_eq!(
        rx.recv().await.unwrap().request_line,
        "GET /health HTTP/1.1"
    );
}

fn auth(kind: HTTPAuthType, creds: &[(&str, &str)]) -> HTTPAuthConfig {
    HTTPAuthConfig {
        auth_type: kind,
        credentials: creds
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<HashMap<_, _>>(),
    }
}

#[tokio::test]
async fn http_basic_bearer_and_apikey_headers_are_sent() {
    let cases = vec![
        (
            auth(HTTPAuthType::Basic, &[("username", "u"), ("password", "p")]),
            "authorization",
            "Basic dTpw",
        ),
        (
            auth(HTTPAuthType::Bearer, &[("token", "tok")]),
            "authorization",
            "Bearer tok",
        ),
        (
            auth(
                HTTPAuthType::ApiKey,
                &[("header", "x-api-key"), ("key", "k1")],
            ),
            "x-api-key",
            "k1",
        ),
    ];
    for (cfg, header, expected) in cases {
        let (url, mut rx) = spawn_http_server(200, "text/plain", "ok").await;
        let t = HTTPTransport::with_auth(&url, cfg).unwrap();
        t.send(&request("m")).await.unwrap();
        let got = rx.recv().await.unwrap();
        assert_eq!(got.header(header), Some(expected));
    }
}

#[tokio::test]
async fn http_none_auth_sends_no_authorization() {
    let (url, mut rx) = spawn_http_server(200, "text/plain", "ok").await;
    let t = HTTPTransport::with_auth(&url, auth(HTTPAuthType::None, &[])).unwrap();
    t.send(&request("m")).await.unwrap();
    assert_eq!(rx.recv().await.unwrap().header("authorization"), None);
}

#[tokio::test]
async fn http_oauth2_without_manager_is_authorization_error() {
    let t =
        HTTPTransport::with_auth("http://127.0.0.1:1", auth(HTTPAuthType::OAuth2, &[])).unwrap();
    assert!(matches!(
        t.send(&request("m")).await,
        Err(Error::AuthorizationError(m)) if m.contains("not configured")
    ));
}

#[tokio::test]
async fn http_oauth2_requires_token_and_user_ids() {
    let manager = std::sync::Arc::new(ricecoder_security::TokenManager::new(std::sync::Arc::new(
        ricecoder_security::AuditLogger::new(std::sync::Arc::new(
            ricecoder_security::MemoryAuditStorage::new(),
        )),
    )));
    let t = HTTPTransport::with_auth("http://127.0.0.1:1", auth(HTTPAuthType::OAuth2, &[]))
        .unwrap()
        .with_oauth_manager(manager.clone());
    // with_auth leaves oauth_manager None and with_oauth_manager sets it
    assert!(matches!(
        t.send(&request("m")).await,
        Err(Error::AuthorizationError(m)) if m.contains("required")
    ));
}

#[tokio::test]
async fn http_oauth2_unknown_token_is_rejected() {
    let manager = std::sync::Arc::new(ricecoder_security::TokenManager::new(std::sync::Arc::new(
        ricecoder_security::AuditLogger::new(std::sync::Arc::new(
            ricecoder_security::MemoryAuditStorage::new(),
        )),
    )));
    let t = HTTPTransport::with_auth(
        "http://127.0.0.1:1",
        auth(
            HTTPAuthType::OAuth2,
            &[("token_id", "nope"), ("user_id", "u")],
        ),
    )
    .unwrap()
    .with_oauth_manager(manager);
    assert!(matches!(
        t.send(&request("m")).await,
        Err(Error::AuthorizationError(m)) if m.contains("Invalid")
    ));
}

#[tokio::test]
async fn stdio_round_trips_through_cat() {
    let t = StdioTransport::new("cat", &[]).unwrap();
    assert!(t.is_connected().await);
    t.send(&request("echo")).await.unwrap();
    match t.receive().await.unwrap() {
        MCPMessage::Request(r) => {
            assert_eq!(r.method, "echo");
            assert_eq!(r.params, json!({"a": 1}));
        }
        other => panic!("unexpected {other:?}"),
    }
    t.close().await.unwrap();
    assert!(!t.is_connected().await);
}

#[tokio::test]
async fn stdio_receive_invalid_json_is_serialization_error() {
    let t = StdioTransport::new("sh", &["-c", "echo not-json"]).unwrap();
    assert!(matches!(
        t.receive().await,
        Err(Error::SerializationError(_))
    ));
}

#[tokio::test]
async fn stdio_receive_eof_is_connection_error() {
    let t = StdioTransport::new("sh", &["-c", "exit 0"]).unwrap();
    assert!(matches!(
        t.receive().await,
        Err(Error::ConnectionError(m)) if m.contains("EOF")
    ));
}

#[test]
fn stdio_spawn_failure_is_connection_error() {
    let err = StdioTransport::new("/definitely/not/a/binary", &[]).unwrap_err();
    assert!(matches!(err, Error::ConnectionError(m) if m.contains("spawn")));
}

#[tokio::test]
async fn sse_send_unsupported_and_receive_before_connect_fails() {
    let t = SSETransport::new("http://127.0.0.1:1/events");
    assert!(matches!(
        t.send(&request("x")).await,
        Err(Error::ValidationError(_))
    ));
    assert!(matches!(
        t.receive().await,
        Err(Error::ConnectionError(m)) if m.contains("not available")
    ));
    assert!(!t.is_connected().await);
}

#[tokio::test]
async fn sse_connect_receives_events() {
    let payload = r#"{"type":"notification","data":{"method":"hello","params":{"n":2}}}"#;
    let body: &'static str = Box::leak(format!("data: {payload}\n\n").into_boxed_str());
    let (url, mut rx) = spawn_http_server(200, "text/event-stream", body).await;
    let mut t = SSETransport::new(&format!("{url}/events"));
    t.connect().await.unwrap();
    assert!(t.is_connected().await);
    match t.receive().await.unwrap() {
        MCPMessage::Notification(n) => {
            assert_eq!(n.method, "hello");
            assert_eq!(n.params, json!({"n": 2}));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(
        rx.recv().await.unwrap().header("accept"),
        Some("text/event-stream")
    );
    t.close().await.unwrap();
    assert!(!t.is_connected().await);
}

fn cfg(kind: TransportType) -> TransportConfig {
    TransportConfig {
        transport_type: kind,
        stdio_config: None,
        http_config: None,
        sse_config: None,
    }
}

#[tokio::test]
async fn factory_requires_matching_config_section() {
    for kind in [
        TransportType::Stdio,
        TransportType::HTTP,
        TransportType::SSE,
    ] {
        assert!(matches!(
            TransportFactory::create(&cfg(kind)),
            Err(Error::ConfigError(_))
        ));
    }
}

#[tokio::test]
async fn factory_builds_each_transport() {
    let mut c = cfg(TransportType::Stdio);
    c.stdio_config = Some(StdioConfig {
        command: "cat".into(),
        args: vec![],
    });
    let t = TransportFactory::create(&c).unwrap();
    assert!(t.is_connected().await);
    t.close().await.unwrap();

    let mut c = cfg(TransportType::HTTP);
    c.http_config = Some(HTTPConfig {
        base_url: "http://127.0.0.1:1".into(),
        timeout_ms: None,
        auth_config: Some(auth(HTTPAuthType::Bearer, &[("token", "t")])),
    });
    assert!(TransportFactory::create(&c).is_ok());
    c.http_config.as_mut().unwrap().auth_config = None;
    assert!(TransportFactory::create(&c).is_ok());

    let mut c = cfg(TransportType::SSE);
    c.sse_config = Some(SSEConfig {
        url: "http://127.0.0.1:1/e".into(),
        reconnect_interval_ms: None,
    });
    let t = TransportFactory::create(&c).unwrap();
    assert!(!t.is_connected().await);
}

#[test]
fn transport_config_json_roundtrip_uses_lowercase_names() {
    let mut c = cfg(TransportType::HTTP);
    c.http_config = Some(HTTPConfig {
        base_url: "http://h".into(),
        timeout_ms: Some(5),
        auth_config: Some(auth(HTTPAuthType::OAuth2, &[])),
    });
    let s = serde_json::to_string(&c).unwrap();
    assert!(s.contains("\"http\""));
    assert!(s.contains("\"oauth2\""));
    let back: TransportConfig = serde_json::from_str(&s).unwrap();
    assert!(matches!(back.transport_type, TransportType::HTTP));
}

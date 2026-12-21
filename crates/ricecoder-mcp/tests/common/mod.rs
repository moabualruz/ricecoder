//! Shared loopback helpers for integration tests.

// Each test binary includes this module and uses only some of the helpers.
#![allow(dead_code)]

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};

/// A captured HTTP request received by the loopback server.
#[derive(Debug, Clone)]
pub struct CapturedRequest {
    pub request_line: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl CapturedRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Start a loopback HTTP server answering every connection with `status` and `body`.
/// Returns the base URL and a receiver of captured requests.
pub async fn spawn_http_server(
    status: u16,
    content_type: &'static str,
    body: &'static str,
) -> (String, mpsc::UnboundedReceiver<CapturedRequest>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end;
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = pos;
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let mut lines = head.lines();
                let request_line = lines.next().unwrap_or("").to_string();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                    .collect();
                let len: usize = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.parse().ok())
                    .unwrap_or(0);
                let mut body_bytes = buf[header_end + 4..].to_vec();
                while body_bytes.len() < len {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body_bytes.extend_from_slice(&tmp[..n]);
                }
                let _ = tx.send(CapturedRequest {
                    request_line,
                    headers,
                    body: String::from_utf8_lossy(&body_bytes).to_string(),
                });
                let resp = format!(
                    "HTTP/1.1 {} X\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    content_type,
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{}", addr), rx)
}

use std::{collections::HashSet, sync::Arc};

use ricecoder_mcp::{
    server_management::ServerConfig,
    transport::{HTTPConfig, TransportConfig, TransportType},
};
use ricecoder_security::{
    audit::{AuditQuery, AuditRecord, AuditStorage},
    AuditLogger, MemoryAuditStorage,
};

pub fn server_config(id: &str) -> ServerConfig {
    ServerConfig {
        id: id.to_string(),
        name: format!("{id}-name"),
        description: "test server".to_string(),
        transport_config: TransportConfig {
            transport_type: TransportType::HTTP,
            stdio_config: None,
            http_config: Some(HTTPConfig {
                base_url: "http://127.0.0.1:1".to_string(),
                timeout_ms: None,
                auth_config: None,
            }),
            sse_config: None,
        },
        auto_start: false,
        health_check_interval_seconds: 3600,
        max_reconnect_attempts: 1,
        auth_config: None,
        enabled_tools: HashSet::new(),
    }
}

/// An in-memory audit pipeline: the security logger plus a handle to read records back.
pub fn audit_pair() -> (Arc<AuditLogger>, Arc<MemoryAuditStorage>) {
    let storage = Arc::new(MemoryAuditStorage::new());
    (Arc::new(AuditLogger::new(storage.clone())), storage)
}

pub async fn all_records(storage: &MemoryAuditStorage) -> Vec<AuditRecord> {
    storage
        .query_records(AuditQuery::default(), 1000)
        .await
        .unwrap()
}

/// Server config whose stdio "server" is a shell one-liner that prints `script_output`
/// (one JSON line) after reading the first request line, then echoes whatever follows.
pub fn scripted_stdio_config(id: &str, response_json: &str) -> ServerConfig {
    use ricecoder_mcp::transport::StdioConfig;
    let mut cfg = server_config(id);
    cfg.transport_config = TransportConfig {
        transport_type: TransportType::Stdio,
        stdio_config: Some(StdioConfig {
            command: "sh".to_string(),
            args: vec![
                "-c".to_string(),
                format!("read line; printf '%s\\n' '{}'; cat", response_json),
            ],
        }),
        http_config: None,
        sse_config: None,
    };
    cfg
}

pub const TOOLS_RESPONSE: &str = r#"{"type":"response","data":{"id":"x","result":{"tools":[{"name":"grep","description":"search","inputSchema":{"type":"object","properties":{"pattern":{"type":"string","description":"regex"},"limit":{"type":"number","default":5}},"required":["pattern"]}},{"name":"bare"},{"description":"nameless"}]}}}"#;

/// Wait until the manager's background health monitor has finished its first (immediate)
/// tick, so it cannot interleave with the test's own start/stop operations. The next tick
/// is 30 seconds away. Works by registering a probe server the monitor must visit.
pub async fn settle(m: &ricecoder_mcp::server_management::ServerManager) {
    let mut probe = server_config("settle-probe");
    probe.max_reconnect_attempts = 0;
    m.register_server(probe).await.unwrap();
    for _ in 0..100_000 {
        let reg = m.get_server("settle-probe").await.unwrap();
        if reg.health.last_error.is_some() {
            m.unregister_server("settle-probe").await.unwrap();
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("health monitor never ticked");
}

use async_trait::async_trait;
use ricecoder_mcp::transport::{
    MCPError as WireError, MCPErrorData as WireErrorData, MCPMessage, MCPNotification, MCPResponse,
    MCPTransport,
};

#[derive(Debug, Clone)]
pub enum Reply {
    Ok(serde_json::Value),
    WrongId,
    RpcError(i32, String),
    Notification,
    TransportFailure,
    Never,
}

/// In-memory transport that records requests and answers each with a scripted reply.
#[derive(Debug)]
pub struct ScriptedTransport {
    pub sent: std::sync::Mutex<Vec<MCPMessage>>,
    reply: std::sync::Mutex<Reply>,
}

impl ScriptedTransport {
    pub fn new(reply: Reply) -> Arc<Self> {
        Arc::new(Self {
            sent: Default::default(),
            reply: std::sync::Mutex::new(reply),
        })
    }

    pub fn sent_methods(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter_map(|m| match m {
                MCPMessage::Request(r) => Some(r.method.clone()),
                _ => None,
            })
            .collect()
    }
}

#[async_trait]
impl MCPTransport for ScriptedTransport {
    async fn send(&self, message: &MCPMessage) -> ricecoder_mcp::Result<()> {
        self.sent.lock().unwrap().push(message.clone());
        Ok(())
    }

    async fn receive(&self) -> ricecoder_mcp::Result<MCPMessage> {
        let id = self
            .sent
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|m| match m {
                MCPMessage::Request(r) => Some(r.id.clone()),
                _ => None,
            })
            .unwrap_or_default();
        let reply = self.reply.lock().unwrap().clone();
        match reply {
            Reply::Ok(result) => Ok(MCPMessage::Response(MCPResponse { id, result })),
            Reply::WrongId => Ok(MCPMessage::Response(MCPResponse {
                id: "other".into(),
                result: serde_json::json!(null),
            })),
            Reply::RpcError(code, message) => Ok(MCPMessage::Error(WireError {
                id: Some(id),
                error: WireErrorData {
                    code,
                    message,
                    data: None,
                },
            })),
            Reply::Notification => Ok(MCPMessage::Notification(MCPNotification {
                method: "n".into(),
                params: serde_json::json!({}),
            })),
            Reply::TransportFailure => {
                Err(ricecoder_mcp::Error::ConnectionError("pipe closed".into()))
            }
            Reply::Never => std::future::pending().await,
        }
    }

    async fn is_connected(&self) -> bool {
        true
    }

    async fn close(&self) -> ricecoder_mcp::Result<()> {
        Ok(())
    }
}

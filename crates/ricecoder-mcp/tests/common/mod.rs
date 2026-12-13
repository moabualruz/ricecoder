//! Shared loopback helpers for integration tests.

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

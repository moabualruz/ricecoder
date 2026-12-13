//! ConnectionManager must really test each registered connection

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};

use async_trait::async_trait;
use ricecoder_industry::{
    connections::{
        AuthMethod, ConnectionConfig, ConnectionHealth, ConnectionManager, ConnectionStatus,
        ToolConnection,
    },
    IndustryError, IndustryResult,
};

struct MockConnection {
    config: ConnectionConfig,
    outcome: Result<bool, String>,
    calls: Arc<AtomicUsize>,
}

impl MockConnection {
    fn new(id: &str, outcome: Result<bool, String>, calls: Arc<AtomicUsize>) -> Self {
        Self {
            config: ConnectionConfig {
                id: id.to_string(),
                tool: "mock".to_string(),
                name: id.to_string(),
                base_url: "http://localhost".to_string(),
                auth_method: AuthMethod::ApiKey {
                    header_name: "x".to_string(),
                    key: "k".to_string(),
                },
                config: HashMap::new(),
                timeout_seconds: 1,
                rate_limit: None,
            },
            outcome,
            calls,
        }
    }
}

#[async_trait]
impl ToolConnection for MockConnection {
    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    fn status(&self) -> ConnectionStatus {
        ConnectionStatus::Connected
    }

    async fn test_connection(&mut self) -> IndustryResult<bool> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.outcome
            .clone()
            .map_err(|message| IndustryError::ConnectionError {
                tool: "mock".to_string(),
                message,
            })
    }

    async fn execute_request(
        &self,
        _method: &str,
        _endpoint: &str,
        _body: Option<serde_json::Value>,
        _headers: Option<HashMap<String, String>>,
    ) -> IndustryResult<serde_json::Value> {
        Ok(serde_json::Value::Null)
    }

    async fn health_metrics(&self) -> IndustryResult<ConnectionHealth> {
        unimplemented!()
    }
}

#[tokio::test]
async fn test_all_connections_reports_real_results() {
    let calls = Arc::new(AtomicUsize::new(0));
    let manager = ConnectionManager::new();
    for (id, outcome) in [
        ("ok", Ok(true)),
        ("down", Ok(false)),
        ("err", Err("boom".to_string())),
    ] {
        manager
            .add_connection(Box::new(MockConnection::new(id, outcome, calls.clone())))
            .await
            .unwrap();
    }

    let results = manager.test_all_connections().await.unwrap();

    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(results.get("ok"), Some(&true));
    assert_eq!(results.get("down"), Some(&false));
    assert_eq!(results.get("err"), Some(&false));
    assert_eq!(manager.list_connections().await.len(), 3);
}

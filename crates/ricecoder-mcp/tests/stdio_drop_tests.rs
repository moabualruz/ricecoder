use std::{sync::mpsc, time::Duration};

use ricecoder_mcp::transport::{MCPTransport, StdioTransport};

/// Dropping a live stdio transport on a current-thread runtime must not deadlock.
#[test]
fn dropping_live_stdio_transport_on_current_thread_runtime_terminates() {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let t = StdioTransport::new("cat", &[]).unwrap();
            assert!(t.is_connected().await);
            drop(t);
        });
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(20))
        .expect("drop of a live StdioTransport deadlocked the runtime");
}

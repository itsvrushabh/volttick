//! WebSocket live telemetry sync for `volttick-web` and `volttick-mobile`.

use crate::types::TelemetrySnapshot;
use futures_util::SinkExt;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

/// Runs a WebSocket broadcast server on `addr` (e.g. `127.0.0.1:9876`).
pub async fn run_ws_server(
    addr: &str,
    tx: broadcast::Sender<TelemetrySnapshot>,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    tracing::info!("VoltTick WebSocket sync listening on ws://{addr}");

    loop {
        let (stream, _) = listener.accept().await?;
        let mut rx = tx.subscribe();
        tokio::spawn(async move {
            if let Ok(mut ws) = accept_async(stream).await {
                while let Ok(snapshot) = rx.recv().await {
                    if let Ok(json) = serde_json::to_string(&snapshot) {
                        if ws.send(Message::Text(json.into())).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
    }
}

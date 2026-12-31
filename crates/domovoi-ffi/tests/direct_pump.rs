#![cfg(feature = "remote")]

use domovoi_ffi::{CoreFfi, tunnel_generate_key};
use domovoi_remote::{Network, RemoteServer, RpcHandler, SecretKey, Ticket as _};
use domovoi_rpc::message::{CAP_WINDOWED_ACK, Greeting, Hello};
use std::sync::Arc;
use tokio::sync::oneshot;

#[tokio::test(flavor = "multi_thread")]
async fn direct_pump_connects_and_streams_without_shell_hop() {
    let (hello_tx, hello_rx) = oneshot::channel::<Hello>();
    let (msg_tx, msg_rx) = oneshot::channel::<String>();
    let hello_tx = Arc::new(tokio::sync::Mutex::new(Some(hello_tx)));
    let msg_tx = Arc::new(tokio::sync::Mutex::new(Some(msg_tx)));

    let rpc: RpcHandler = Arc::new(move |_peer, mut reader, mut writer| {
        let hello_tx = hello_tx.clone();
        let msg_tx = msg_tx.clone();
        Box::pin(async move {
            let hello_bytes = reader.next().await.unwrap().unwrap();
            let hello: Hello = serde_json::from_slice(&hello_bytes).unwrap();
            if let Some(tx) = hello_tx.lock().await.take() {
                let _ = tx.send(hello);
            }
            let welcome = serde_json::to_vec(&Greeting::Welcome).unwrap();
            writer.send(&welcome).await.unwrap();
            // Send one frame from server to client straight into CoreFfi.
            writer.send(br#"{"_tag":"Pong"}"#).await.unwrap();
            // Read one frame sent via CoreFfi::pump_send.
            if let Ok(Some(bytes)) = reader.next().await
                && let Some(tx) = msg_tx.lock().await.take()
            {
                let _ = tx.send(String::from_utf8(bytes).unwrap());
            }
            writer.finish().await;
        })
    });

    let server = RemoteServer::start_with_rpc(
        SecretKey::generate(),
        Network::Direct { port: 0 },
        axum::Router::new(),
        Some(rpc),
    )
    .await
    .unwrap();
    let ticket = server.loopback_ticket().encode_string();

    let core = Arc::new(CoreFfi::new());
    let core_for_start = core.clone();
    let key = tunnel_generate_key();
    let port = tokio::task::spawn_blocking(move || {
        core_for_start.pump_start(
            key,
            ticket,
            String::new(),
            0,
            1,
            String::new(),
            "bearer-tok".into(),
            1,
        )
    })
    .await
    .unwrap()
    .unwrap();
    assert!(port > 0);

    let hello = hello_rx.await.unwrap();
    assert_eq!(hello.bearer.as_deref(), Some("bearer-tok"));
    assert!(hello.ticket.is_empty());
    assert!(hello.capabilities.iter().any(|c| c == CAP_WINDOWED_ACK));

    let core_for_send = core.clone();
    tokio::task::spawn_blocking(move || core_for_send.pump_send(r#"{"_tag":"Ping"}"#.into()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(msg_rx.await.unwrap(), r#"{"_tag":"Ping"}"#);

    let status: serde_json::Value = serde_json::from_str(&core.pump_status()).unwrap();
    assert_eq!(status["connected"], true);

    let core_for_stop = core.clone();
    tokio::task::spawn_blocking(move || core_for_stop.pump_stop())
        .await
        .unwrap();
    assert_eq!(core.pump_status(), "null");
    server.shutdown().await;
}

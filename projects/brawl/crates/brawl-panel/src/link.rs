//! The connection to the server, which every call of the page travels over.

use std::io;

use anyhow::Context;
use brawl_server_api::Api;
use bytes::Bytes;
use futures::{SinkExt, StreamExt, future};
use remoc::ConnectExt;
use websocket_web::{Msg, WebSocket};

/// Opens the WebSocket at `/api` of the site the page came from, and takes the API the server
/// sends down it.
pub(crate) async fn connect() -> anyhow::Result<Api> {
    let origin = web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .context("the page has no address")?;
    // `http` becomes `ws`, and `https` becomes `wss`.
    let address = format!("{}/api", origin.replacen("http", "ws", 1));
    let socket = WebSocket::connect(&address).await?;
    let (socket_tx, socket_rx) = socket.into_split();

    // remoc sends each of its packets as one binary message, and uses no other kind.
    let transport_tx = socket_tx
        .with(|packet: Bytes| future::ready(Ok::<_, io::Error>(Msg::Binary(packet.into()))));
    let transport_rx = socket_rx.filter_map(|message| {
        future::ready(match message {
            Ok(Msg::Binary(packet)) => Some(Ok(Bytes::from(packet))),
            Ok(Msg::Text(_)) => None,
            Err(error) => Some(Err(error)),
        })
    });
    let api = remoc::Connect::framed(remoc::Cfg::default(), transport_tx, transport_rx)
        .consume()
        .await?;

    Ok(api)
}

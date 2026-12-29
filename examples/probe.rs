//! Connects to a server, lists the channels and disconnects. Sends no audio.

use anyhow::{Result, bail};
use futures::prelude::*;
use tokio::time::{Duration, sleep, timeout};
use tsclientlib::{Connection, DisconnectOptions, StreamItem};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt::init();
    let Some(address) = std::env::args().nth(1) else {
        bail!("usage: probe <host:port>")
    };
    let mut options = Connection::build(address).name("MusicBot-Probe");
    if let Ok(password) = std::env::var("TS_PASSWORD") {
        options = options.password(password);
    }
    if let Some(channel) = std::env::args().nth(2) {
        options = options.channel(channel);
    }
    let mut con = options.connect()?;

    let first = timeout(
        Duration::from_secs(30),
        con.events()
            .try_filter(|e| future::ready(matches!(e, StreamItem::BookEvents(_))))
            .next(),
    )
    .await?;
    match first {
        Some(result) => drop(result?),
        None => bail!("connection closed"),
    }

    let mut events = con.events();
    let wait = sleep(Duration::from_secs(2));
    tokio::pin!(wait);
    loop {
        tokio::select! {
            _ = &mut wait => break,
            item = events.next() => match item {
                Some(item) => drop(item?),
                None => bail!("disconnected"),
            }
        }
    }
    drop(events);

    let state = con.get_state()?;
    println!("connected to: {}", state.server.name);
    for channel in state.channels.values() {
        println!("channel {}: {}", channel.id.0, channel.name);
    }
    if let Some(own) = state.clients.get(&state.own_client) {
        println!("own channel: {}", own.channel.0);
        println!("own server groups: {:?}", own.server_groups);
    }

    for client in state.clients.values() {
        println!("client {}: avatar '{}'", client.name, client.avatar_hash);
    }

    con.disconnect(DisconnectOptions::new())?;
    con.events().for_each(|_| future::ready(())).await;
    Ok(())
}

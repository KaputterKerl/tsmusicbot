//! Minimal TeamSpeak music bot. It only opens outgoing connections.

mod audio;
mod avatar;
mod bot;
mod commands;
mod config;
mod queue;
mod volume;
mod youtube;

use std::path::PathBuf;

use anyhow::{Result, bail};
use futures::prelude::*;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::time::{Duration, MissedTickBehavior, interval};
use tsclientlib::events::Event;
use tsclientlib::{Connection, DisconnectOptions, MessageTarget, OutCommandExt, StreamItem};
use tsproto_packets::packets::{AudioData, CodecType, OutAudio};

use crate::avatar::Avatar;
use crate::bot::{Audio, Bot, split_message};
use crate::config::Config;
use crate::volume::Volume;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::ERROR)
        .init();
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or("config.toml".into());
    let config = Config::load(&path)?;

    let mut options = Connection::build(config.server.clone())
        .name(config.nickname.clone())
        .identity(config::load_identity(&config.identity_file)?);
    if let Some(password) = config.server_password()? {
        options = options.password(password);
    }
    if let Some(channel) = config.channel.clone() {
        options = options.channel(channel);
    }
    let mut con = options.connect()?;

    let (sender, mut results) = mpsc::channel(8);
    let mut bot = Bot::new(
        sender,
        config.cookies_file.clone(),
        Volume::load(config.identity_file.with_file_name("volume"))?,
    );
    let mut avatar = config.avatar_file.as_deref().and_then(Avatar::load);
    let (uploaded, mut uploads) = mpsc::channel(1);
    let mut tick = interval(Duration::from_millis(20));
    tick.set_missed_tick_behavior(MissedTickBehavior::Burst);
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut connected = false;

    loop {
        tokio::select! {
            item = async { con.events().next().await } => match item {
                Some(Ok(StreamItem::BookEvents(events))) => {
                    if !connected {
                        connected = true;
                        // The server may have asked for a higher identity level.
                        if let Some(identity) = con.get_options().get_identity() {
                            config::save_identity(&config.identity_file, identity)?;
                        }
                        println!("connected");
                        if let Some(avatar) = &mut avatar {
                            avatar.start(&mut con)?;
                        }
                    }
                    for event in events {
                        handle(&mut bot, &con, event)?;
                    }
                }
                // Exit and let the container restart the bot with a clean state.
                Some(Ok(StreamItem::DisconnectedTemporarily(reason))) => {
                    bail!("disconnected: {reason:?}");
                }
                Some(Ok(StreamItem::FileUpload(handle, result))) => {
                    if let Some(avatar) = &mut avatar
                        && avatar.is_pending(&handle)
                    {
                        avatar.upload(result.stream, uploaded.clone());
                    }
                }
                Some(Ok(StreamItem::FiletransferFailed(_, error))) => {
                    eprintln!("avatar upload refused: {error}");
                }
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(error.into()),
                None => bail!("connection closed"),
            },
            Some((generation, target, lookup)) = results.recv() => {
                bot.finished(generation, target, lookup);
            }
            Some(()) = uploads.recv() => {
                if let Some(avatar) = &avatar {
                    avatar.announce(&mut con)?;
                }
            }
            _ = tick.tick(), if connected => match bot.next_audio() {
                Audio::Frame(frame) => send_audio(&mut con, &frame)?,
                Audio::End => send_audio(&mut con, &[])?,
                Audio::Idle => {}
            },
            _ = terminate.recv() => break,
            _ = interrupt.recv() => break,
        }

        for reply in std::mem::take(&mut bot.replies) {
            for part in split_message(&reply.text) {
                let command = con.get_state()?.send_message(reply.target, &part);
                command.send(&mut con)?;
            }
        }
    }

    con.disconnect(DisconnectOptions::new())?;
    con.events().for_each(|_| future::ready(())).await;
    Ok(())
}

/// Reacts to private messages and to the channel chat.
fn handle(bot: &mut Bot, con: &Connection, event: Event) -> Result<()> {
    let Event::Message {
        target,
        invoker,
        message,
    } = event
    else {
        return Ok(());
    };
    if invoker.id == con.get_state()?.own_client {
        return Ok(());
    }
    let answer_to = match target {
        MessageTarget::Channel => MessageTarget::Channel,
        MessageTarget::Client(_) => MessageTarget::Client(invoker.id),
        MessageTarget::Server | MessageTarget::Poke(_) => return Ok(()),
    };
    if let Some(command) = commands::parse(&message) {
        bot.command(command, invoker.id, answer_to);
    }
    Ok(())
}

fn send_audio(con: &mut Connection, data: &[u8]) -> Result<()> {
    if con.can_send_audio() {
        let audio = AudioData::C2S {
            id: 0,
            codec: CodecType::OpusMusic,
            data,
        };
        con.send_audio(OutAudio::new(&audio))?;
    }
    Ok(())
}

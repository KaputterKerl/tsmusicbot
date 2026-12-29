//! Bot state: what is playing, what waits and what to answer.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tsclientlib::{ClientId, MessageTarget};

use crate::audio::{Chunk, Player};
use crate::commands::Command;
use crate::queue::{MAX_QUEUE, Queue, Track};
use crate::volume::Volume;
use crate::youtube::{self, Info, Link};

const MAX_LOOKUPS: usize = 3;
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// Frames played before the next track is looked up.
const PREPARE_AFTER: u64 = 100;
const QUEUE_LINES: usize = 15;
/// TeamSpeak rejects longer chat messages.
const MESSAGE_BYTES: usize = 1000;

const HELP: &str = "!y <Link> abspielen oder einreihen\n\
    !ys <Begriff> suchen, dann !1 bis !5\n\
    !yp <Link|ID> Playlist einreihen\n\
    !q Warteschlange, !np aktueller Titel\n\
    !skip, !remove <n>, !shuffle, !clear, !stop\n\
    !vol <0-100> Lautstärke";

/// Result of a background lookup.
pub enum Lookup {
    Add(Result<Vec<Track>, String>),
    Search(ClientId, Result<Vec<Track>, String>),
    Prepared(String, Option<Arc<Info>>),
}

pub struct Reply {
    pub target: MessageTarget,
    pub text: String,
}

pub enum Audio {
    Frame(Vec<u8>),
    /// The track is over and the voice stream has to be closed.
    End,
    Idle,
}

struct Playing {
    track: Track,
    player: Player,
    started: Instant,
    frames: u64,
}

pub struct Bot {
    queue: Queue,
    playing: Option<Playing>,
    searches: Vec<(ClientId, Vec<Track>)>,
    lookups: usize,
    /// Raised by `!stop` and `!clear` so that older lookups are dropped.
    generation: u64,
    results: mpsc::Sender<(u64, MessageTarget, Lookup)>,
    cookies: Option<PathBuf>,
    volume: Volume,
    /// Last video that was looked up in advance.
    prepared: String,
    pub replies: Vec<Reply>,
}

/// Titles come from the internet and must not be read as BBCode.
fn clean(title: &str) -> String {
    title
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '[' => '(',
            ']' => ')',
            c => c,
        })
        .collect()
}

/// Splits a long answer at line breaks.
pub fn split_message(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    for line in text.lines() {
        let mut end = line.len().min(MESSAGE_BYTES);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        let line = &line[..end];
        let last = parts.last_mut().expect("never empty");
        if !last.is_empty() && last.len() + line.len() + 1 > MESSAGE_BYTES {
            parts.push(line.to_string());
        } else {
            if !last.is_empty() {
                last.push('\n');
            }
            last.push_str(line);
        }
    }
    parts
}

impl Bot {
    pub fn new(
        results: mpsc::Sender<(u64, MessageTarget, Lookup)>,
        cookies: Option<PathBuf>,
        volume: Volume,
    ) -> Self {
        Self {
            queue: Queue::default(),
            playing: None,
            searches: Vec::new(),
            lookups: 0,
            generation: 0,
            results,
            cookies,
            volume,
            prepared: String::new(),
            replies: Vec::new(),
        }
    }

    fn reply(&mut self, target: MessageTarget, text: impl Into<String>) {
        self.replies.push(Reply {
            target,
            text: text.into(),
        });
    }

    pub fn command(&mut self, command: Command, from: ClientId, target: MessageTarget) {
        match command {
            Command::Play(arg) => match youtube::parse_link(&arg) {
                Some(Link::Video(id)) => self.look_up(target, move |cookies| async move {
                    let found = youtube::video(&id, cookies.as_deref()).await;
                    Lookup::Add(text_error(found.map(|t| t.into_iter().collect())))
                }),
                Some(Link::Playlist(id)) => self.add_playlist(id, target),
                None => self.reply(target, "Benutzung: !y <YouTube-Link>"),
            },
            Command::Playlist(arg) => match youtube::playlist_id(&arg) {
                Some(id) => self.add_playlist(id, target),
                None => self.reply(target, "Benutzung: !yp <Playlist-Link oder ID>"),
            },
            Command::Search(term) if term.is_empty() => {
                self.reply(target, "Benutzung: !ys <Suchbegriff>");
            }
            Command::Search(term) => self.look_up(target, move |cookies| async move {
                let found = youtube::search(&term, cookies.as_deref()).await;
                Lookup::Search(from, text_error(found))
            }),
            Command::Pick(number) => {
                let track = self
                    .searches
                    .iter()
                    .find(|(id, _)| *id == from)
                    .and_then(|(_, tracks)| tracks.get(number - 1))
                    .cloned();
                match track {
                    Some(track) => self.add(vec![track], target),
                    None => self.reply(target, "Erst suchen mit !ys <Begriff>"),
                }
            }
            Command::ShowQueue => {
                let mut text = format!("Warteschlange: {}", self.queue.len());
                for (i, track) in self.queue.iter().take(QUEUE_LINES).enumerate() {
                    text.push_str(&format!("\n{}. {}", i + 1, clean(&track.title)));
                }
                if self.queue.len() > QUEUE_LINES {
                    text.push_str("\n…");
                }
                self.reply(target, text);
            }
            Command::NowPlaying => {
                let text = match &self.playing {
                    Some(playing) => format!("Läuft: {}", clean(&playing.track.title)),
                    None => "Es läuft nichts.".to_string(),
                };
                self.reply(target, text);
            }
            Command::Skip => {
                if self.playing.take().is_none() {
                    self.reply(target, "Es läuft nichts.");
                } else {
                    self.play_next();
                }
            }
            Command::Remove(number) => match number.and_then(|n| self.queue.remove(n)) {
                Some(track) => self.reply(target, format!("Entfernt: {}", clean(&track.title))),
                None => self.reply(target, "Benutzung: !remove <Nummer aus !q>"),
            },
            Command::Shuffle => {
                self.queue.shuffle();
                self.reply(target, "Warteschlange gemischt.");
            }
            Command::Clear => {
                self.generation += 1;
                self.queue.clear();
                self.reply(target, "Warteschlange geleert.");
            }
            Command::Stop => {
                self.generation += 1;
                self.queue.clear();
                self.playing = None;
                self.reply(target, "Gestoppt.");
            }
            Command::Volume(None) => {
                let text = format!("Lautstärke: {} %", self.volume.percent());
                self.reply(target, text);
            }
            Command::Volume(Some(arg)) => match arg.trim_end_matches('%').trim().parse::<u8>() {
                Ok(percent) if percent <= 100 => {
                    self.volume.set(percent);
                    self.reply(target, format!("Lautstärke: {percent} %"));
                }
                _ => self.reply(target, "Benutzung: !vol <0-100>"),
            },
            Command::Help => self.reply(target, HELP),
        }
    }

    fn add_playlist(&mut self, id: String, target: MessageTarget) {
        self.look_up(target, move |cookies| async move {
            Lookup::Add(text_error(youtube::playlist(&id, cookies.as_deref()).await))
        });
    }

    fn look_up<F, Fut>(&mut self, target: MessageTarget, work: F)
    where
        F: FnOnce(Option<PathBuf>) -> Fut,
        Fut: std::future::Future<Output = Lookup> + Send + 'static,
    {
        if self.lookups >= MAX_LOOKUPS {
            self.reply(target, "Moment, ich suche noch.");
            return;
        }
        self.lookups += 1;
        let future = work(self.cookies.clone());
        let results = self.results.clone();
        let generation = self.generation;
        tokio::spawn(async move {
            let _ = results.send((generation, target, future.await)).await;
        });
    }

    pub fn finished(&mut self, generation: u64, target: MessageTarget, lookup: Lookup) {
        if let Lookup::Prepared(id, info) = lookup {
            if let Some(info) = info {
                self.queue.prepare(&id, info);
            }
            return;
        }
        self.lookups = self.lookups.saturating_sub(1);
        if generation != self.generation {
            return;
        }
        match lookup {
            Lookup::Prepared(..) => {}
            Lookup::Add(Ok(tracks)) => self.add(tracks, target),
            Lookup::Search(from, Ok(tracks)) if !tracks.is_empty() => {
                let mut text = String::from("Treffer:");
                for (i, track) in tracks.iter().enumerate() {
                    text.push_str(&format!("\n!{} {}", i + 1, clean(&track.title)));
                }
                self.searches.retain(|(id, _)| *id != from);
                self.searches.push((from, tracks));
                if self.searches.len() > 20 {
                    self.searches.remove(0);
                }
                self.reply(target, text);
            }
            Lookup::Search(_, Ok(_)) => self.reply(target, "Nichts gefunden."),
            Lookup::Add(Err(error)) | Lookup::Search(_, Err(error)) => {
                eprintln!("lookup failed: {error}");
                self.reply(target, "YouTube-Abfrage fehlgeschlagen.");
            }
        }
    }

    /// Appends tracks behind the queue. A running track is never interrupted.
    fn add(&mut self, tracks: Vec<Track>, target: MessageTarget) {
        let first = tracks.first().map(|t| clean(&t.title));
        let Some(first) = first else {
            self.reply(
                target,
                "Nicht abspielbar (privat, live oder länger als 3 Stunden).",
            );
            return;
        };
        let added = self.queue.extend(tracks);
        let text = match added {
            0 => format!("Warteschlange ist voll ({MAX_QUEUE})."),
            1 => format!("Eingereiht: {first}"),
            n => format!("{n} Titel eingereiht."),
        };
        self.reply(target, text);
        if self.playing.is_none() {
            self.play_next();
        }
    }

    fn play_next(&mut self) {
        self.playing = self.queue.pop().map(|track| Playing {
            player: Player::start(&track, self.cookies.as_deref()),
            track,
            started: Instant::now(),
            frames: 0,
        });
        if let Some(playing) = &self.playing {
            let text = format!("Spiele: {}", clean(&playing.track.title));
            self.reply(MessageTarget::Channel, text);
        }
    }

    /// Looks the next track up while the current one plays, so that it starts at once.
    fn prepare_next(&mut self) {
        let Some(next) = self.queue.front() else {
            return;
        };
        if next.info.is_some() || next.id == self.prepared {
            return;
        }
        let id = next.id.clone();
        self.prepared = id.clone();
        let cookies = self.cookies.clone();
        let results = self.results.clone();
        let generation = self.generation;
        tokio::spawn(async move {
            let found = youtube::video(&id, cookies.as_deref()).await;
            let info = found.ok().flatten().and_then(|track| track.info);
            let lookup = Lookup::Prepared(id, info);
            let _ = results
                .send((generation, MessageTarget::Channel, lookup))
                .await;
        });
    }

    /// Called every 20 ms.
    pub fn next_audio(&mut self) -> Audio {
        let Some(playing) = &mut self.playing else {
            return Audio::Idle;
        };
        let failure = match playing.player.chunks.try_recv() {
            Ok(Chunk::Frame(samples)) => {
                playing.frames += 1;
                if playing.frames >= PREPARE_AFTER {
                    self.prepare_next();
                }
                return match self.volume.encode(samples) {
                    Ok(packet) => Audio::Frame(packet),
                    Err(error) => {
                        eprintln!("encoding failed: {error}");
                        Audio::Idle
                    }
                };
            }
            Ok(Chunk::Failed(error)) => Some(error),
            Err(mpsc::error::TryRecvError::Disconnected) => None,
            Err(mpsc::error::TryRecvError::Empty) => {
                if playing.frames > 0 || playing.started.elapsed() < START_TIMEOUT {
                    return Audio::Idle;
                }
                Some("no audio within the start timeout".to_string())
            }
        };
        if let Some(error) = failure {
            eprintln!("playback of {} failed: {error}", playing.track.id);
            let text = format!("Abspielen fehlgeschlagen: {}", clean(&playing.track.title));
            self.reply(MessageTarget::Channel, text);
        }
        self.play_next();
        Audio::End
    }
}

fn text_error<T>(result: anyhow::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("{error:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_long_answers_and_removes_bbcode() {
        let text = vec!["ä".repeat(300); 4].join("\n");
        let parts = split_message(&text);
        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|p| p.len() <= MESSAGE_BYTES));
        assert_eq!(clean("[url]x[/url]\n"), "(url)x(/url)");
    }
}

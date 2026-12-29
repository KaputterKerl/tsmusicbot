//! Link validation and `yt-dlp` calls.
//!
//! Chat input never reaches `yt-dlp` as a URL: only the video or playlist ID is
//! taken from a link and a new canonical URL is built from it.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::Semaphore;

use crate::queue::{MAX_QUEUE, Track};

const MAX_SECONDS: f64 = 3.0 * 60.0 * 60.0;
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, PartialEq)]
pub enum Link {
    Video(String),
    Playlist(String),
}

fn is_id(text: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Accepts YouTube links only. A link with both `v=` and `list=` counts as a video.
pub fn parse_link(input: &str) -> Option<Link> {
    let input = input.trim();
    let rest = input
        .strip_prefix("https://")
        .or_else(|| input.strip_prefix("http://"))?;
    let (host, tail) = rest.split_once('/')?;
    let tail = tail.split('#').next()?;
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let param = |name: &str| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    let video = |id: &str| is_id(id, 11, 11).then(|| Link::Video(id.to_string()));

    match host.to_ascii_lowercase().as_str() {
        "youtu.be" => video(path.trim_end_matches('/')),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
            for prefix in ["shorts/", "live/", "embed/"] {
                if let Some(id) = path.strip_prefix(prefix) {
                    return video(id.trim_end_matches('/'));
                }
            }
            if let Some(id) = param("v") {
                return video(id);
            }
            param("list")
                .filter(|id| is_id(id, 10, 64))
                .map(|id| Link::Playlist(id.to_string()))
        }
        _ => None,
    }
}

/// A playlist given either as a link containing `list=` or as a bare ID.
pub fn playlist_id(input: &str) -> Option<String> {
    let input = input.trim();
    let id = match input.split_once("list=") {
        Some((start, rest)) => {
            parse_link(&format!("{}list={}", start, rest.split('&').next()?))?;
            rest.split(['&', '#']).next()?
        }
        None => input,
    };
    is_id(id, 10, 64).then(|| id.to_string())
}

pub fn video_url(id: &str) -> String {
    format!("https://www.youtube.com/watch?v={id}")
}

/// A full lookup runs a JavaScript engine that needs about 300 MB, so only one at a time.
static FULL_LOOKUP: Semaphore = Semaphore::const_new(1);
/// Stream addresses stored in a lookup expire after a few hours.
const INFO_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// Result of a full lookup in a temporary file.
#[derive(Debug, PartialEq)]
pub struct Info {
    path: PathBuf,
    created: Instant,
}

impl Info {
    pub fn path(&self) -> Option<&Path> {
        (self.created.elapsed() < INFO_LIFETIME).then_some(&self.path)
    }
}

impl Drop for Info {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Private copy of the cookie file, because `yt-dlp` writes the jar back.
pub struct CookieCopy(Option<PathBuf>);

impl CookieCopy {
    pub fn new(source: Option<&Path>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let copy = source.filter(|p| p.is_file()).and_then(|source| {
            let target = std::env::temp_dir().join(format!(
                "tsmusicbot-{}-{}.cookies",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::copy(source, &target).ok().map(|_| target)
        });
        Self(copy)
    }

    pub fn apply(&self, command: &mut Command) {
        if let Some(path) = &self.0 {
            command.arg("--cookies").arg(path);
        }
    }
}

impl Drop for CookieCopy {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `full` also resolves the stream addresses, which titles and lists do not need.
async fn dump_json(target: &str, cookies: Option<&Path>, full: bool) -> Result<Vec<u8>> {
    let cookies = CookieCopy::new(cookies);
    let mut command = Command::new("yt-dlp");
    command.args(["--ignore-config", "--no-warnings", "--flat-playlist", "-J"]);
    command.arg("--playlist-end").arg(MAX_QUEUE.to_string());
    if !full {
        command.args(["--extractor-args", "youtube:player_skip=js"]);
    }
    cookies.apply(&mut command);
    command
        .arg("--")
        .arg(target)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(LOOKUP_TIMEOUT, command.output())
        .await
        .context("yt-dlp timed out")?
        .context("could not start yt-dlp")?;
    if !output.status.success() {
        bail!(
            "yt-dlp failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

async fn flat(target: &str, cookies: Option<&Path>) -> Result<Value> {
    Ok(serde_json::from_slice(
        &dump_json(target, cookies, false).await?,
    )?)
}

/// Live streams and very long videos are left out.
fn track_from(entry: &Value) -> Option<Track> {
    let id = entry["id"].as_str().filter(|id| is_id(id, 11, 11))?;
    let title = entry["title"].as_str()?;
    let live = matches!(
        entry["live_status"].as_str(),
        Some("is_live" | "is_upcoming")
    );
    let too_long = entry["duration"].as_f64().is_some_and(|s| s > MAX_SECONDS);
    if live || too_long || title == "[Private video]" || title == "[Deleted video]" {
        return None;
    }
    Some(Track {
        id: id.to_string(),
        title: title.to_string(),
        info: None,
    })
}

fn entries(json: &Value) -> Vec<Track> {
    json["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(track_from)
        .collect()
}

/// Looks a single video up completely and keeps the result for playback.
pub async fn video(id: &str, cookies: Option<&Path>) -> Result<Option<Track>> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let _permit = FULL_LOOKUP.acquire().await?;
    let json = dump_json(&video_url(id), cookies, true).await?;
    let Some(mut track) = track_from(&serde_json::from_slice(&json)?) else {
        return Ok(None);
    };
    let path = std::env::temp_dir().join(format!(
        "tsmusicbot-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, json)?;
    track.info = Some(Arc::new(Info {
        path,
        created: Instant::now(),
    }));
    Ok(Some(track))
}

pub async fn playlist(id: &str, cookies: Option<&Path>) -> Result<Vec<Track>> {
    let url = format!("https://www.youtube.com/playlist?list={id}");
    Ok(entries(&flat(&url, cookies).await?))
}

pub async fn search(term: &str, cookies: Option<&Path>) -> Result<Vec<Track>> {
    Ok(entries(&flat(&format!("ytsearch5:{term}"), cookies).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video_id() -> Option<Link> {
        Some(Link::Video("jNQXAC9IVRw".into()))
    }

    #[test]
    fn reads_video_links() {
        for link in [
            "https://youtu.be/jNQXAC9IVRw?si=abc",
            "https://www.youtube.com/watch?v=jNQXAC9IVRw&list=PL1234567890",
            "https://youtube.com/shorts/jNQXAC9IVRw",
            "https://music.youtube.com/watch?feature=x&v=jNQXAC9IVRw#t=1",
        ] {
            assert_eq!(parse_link(link), video_id(), "{link}");
        }
    }

    #[test]
    fn reads_playlist_links_and_ids() {
        let id = "PL1234567890abc";
        let link = format!("https://www.youtube.com/playlist?list={id}");
        assert_eq!(parse_link(&link), Some(Link::Playlist(id.into())));
        assert_eq!(playlist_id(&link), Some(id.into()));
        assert_eq!(playlist_id(id), Some(id.into()));
    }

    #[test]
    fn reads_youtube_music_links() {
        let album = "OLAK5uy_abcdefghijklmnopqrstuvwxyz0123456";
        let link = format!("https://music.youtube.com/playlist?list={album}&si=abc");
        assert_eq!(parse_link(&link), Some(Link::Playlist(album.into())));
        assert_eq!(playlist_id(&link), Some(album.into()));
        let song = "https://music.youtube.com/watch?v=jNQXAC9IVRw&si=abc";
        assert_eq!(parse_link(song), video_id());
    }

    #[test]
    fn rejects_everything_else() {
        for input in [
            "file:///etc/passwd",
            "http://127.0.0.1/watch?v=jNQXAC9IVRw",
            "https://youtube.com.example.org/watch?v=jNQXAC9IVRw",
            "https://user@youtube.com/watch?v=jNQXAC9IVRw",
            "https://youtu.be/--exec",
            "--exec=id",
        ] {
            assert_eq!(parse_link(input), None, "{input}");
        }
        assert_eq!(playlist_id("https://example.org/?list=PL1234567890"), None);
    }

    #[test]
    fn skips_live_and_overlong_entries() {
        let json = serde_json::json!({"entries": [
            {"id": "aaaaaaaaaaa", "title": "ok", "duration": 60},
            {"id": "bbbbbbbbbbb", "title": "live", "live_status": "is_live"},
            {"id": "ccccccccccc", "title": "long", "duration": 20000},
        ]});
        assert_eq!(entries(&json).len(), 1);
    }
}

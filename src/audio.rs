//! Audio pipeline: `yt-dlp` into `ffmpeg`, which produces raw 48 kHz stereo samples.

use std::path::Path;
use std::process::Stdio;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::queue::Track;
use crate::youtube::{CookieCopy, video_url};

/// Two seconds of buffered 20 ms frames.
const BUFFERED_FRAMES: usize = 100;
/// 20 ms of 48 kHz stereo as signed 16 bit samples.
const FRAME_BYTES: usize = 960 * 2 * 2;

pub enum Chunk {
    Frame(Vec<i16>),
    Failed(String),
}

/// A running pipeline. Dropping it kills both processes.
pub struct Player {
    pub chunks: mpsc::Receiver<Chunk>,
    task: JoinHandle<()>,
}

impl Drop for Player {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Player {
    pub fn start(track: &Track, cookies: Option<&Path>) -> Self {
        let (sender, chunks) = mpsc::channel(BUFFERED_FRAMES);
        let track = track.clone();
        let cookies = cookies.map(Path::to_path_buf);
        let task = tokio::spawn(async move {
            let url = video_url(&track.id);
            let info = track.info.as_deref().and_then(|info| info.path());
            let mut frames = 0;
            let cookies = cookies.as_deref();
            let mut result = stream(&url, info, cookies, &sender, &mut frames).await;
            // The stored addresses may be outdated: ask again if nothing was played.
            if info.is_some() && frames == 0 && result.is_err() {
                result = stream(&url, None, cookies, &sender, &mut frames).await;
            }
            if let Err(error) = result {
                let _ = sender.send(Chunk::Failed(format!("{error:#}"))).await;
            }
        });
        Self { chunks, task }
    }
}

async fn stream(
    url: &str,
    info: Option<&Path>,
    cookies: Option<&Path>,
    sender: &mpsc::Sender<Chunk>,
    frames: &mut u64,
) -> Result<()> {
    let cookies = CookieCopy::new(cookies);
    let mut download = Command::new("yt-dlp");
    download.args(["--ignore-config", "--no-playlist", "--no-progress", "-q"]);
    download.args(["-f", "bestaudio/best", "-o", "-"]);
    cookies.apply(&mut download);
    match info {
        Some(info) => download.arg("--load-info-json").arg(info),
        None => download.arg("--").arg(url),
    };
    download
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut download = download
        .kill_on_drop(true)
        .spawn()
        .context("could not start yt-dlp")?;
    let source: Stdio = download
        .stdout
        .take()
        .context("no yt-dlp output")?
        .try_into()?;

    let mut encode = Command::new("ffmpeg");
    encode.args(["-hide_banner", "-loglevel", "error", "-i", "pipe:0", "-vn"]);
    encode.args(["-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]);
    encode
        .stdin(source)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    let mut encode = encode
        .kill_on_drop(true)
        .spawn()
        .context("could not start ffmpeg")?;
    let output = encode.stdout.take().context("no ffmpeg output")?;

    read_pcm(output, sender, frames).await?;
    let downloaded = download.wait().await?;
    let encoded = encode.wait().await?;
    if *frames == 0 || !downloaded.success() || !encoded.success() {
        bail!("yt-dlp: {downloaded}, ffmpeg: {encoded}, frames: {frames}");
    }
    Ok(())
}

/// Cuts the sample stream into 20 ms frames. A shorter rest is padded with silence.
async fn read_pcm(
    mut input: impl AsyncRead + Unpin,
    sender: &mpsc::Sender<Chunk>,
    frames: &mut u64,
) -> Result<()> {
    loop {
        let mut bytes = [0; FRAME_BYTES];
        let mut filled = 0;
        while filled < FRAME_BYTES {
            match input.read(&mut bytes[filled..]).await? {
                0 => break,
                read => filled += read,
            }
        }
        if filled == 0 {
            return Ok(());
        }
        let samples = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        if sender.send(Chunk::Frame(samples)).await.is_err() {
            return Ok(());
        }
        *frames += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cuts_frames_and_pads_the_rest() {
        let data = vec![1; FRAME_BYTES + 4];
        let (sender, mut receiver) = mpsc::channel(8);
        let mut frames = 0;
        read_pcm(data.as_slice(), &sender, &mut frames)
            .await
            .unwrap();
        assert_eq!(frames, 2);
        for expected in [[257, 257], [257, 0]] {
            let Some(Chunk::Frame(frame)) = receiver.recv().await else {
                panic!("no frame")
            };
            assert_eq!(frame.len(), FRAME_BYTES / 2);
            assert_eq!([frame[1], frame[frame.len() - 1]], expected);
        }
    }

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            info: None,
        }
    }

    /// A stored lookup has to be enough to start playing.
    #[tokio::test]
    #[ignore]
    async fn streams_from_a_stored_lookup() {
        let found = crate::youtube::video("jNQXAC9IVRw", None)
            .await
            .unwrap()
            .unwrap();
        assert!(found.info.is_some());
        let started = std::time::Instant::now();
        let mut player = Player::start(&found, None);
        let Some(Chunk::Frame(_)) = player.chunks.recv().await else {
            panic!("no audio")
        };
        println!("first frame after {:?}", started.elapsed());
    }

    /// Needs network, `yt-dlp` and `ffmpeg`: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn streams_a_real_video() {
        let cookies = std::env::var_os("TEST_COOKIES").map(std::path::PathBuf::from);
        let mut player = Player::start(&track("jNQXAC9IVRw"), cookies.as_deref());
        let mut frames = 0;
        while let Some(chunk) = player.chunks.recv().await {
            match chunk {
                Chunk::Frame(frame) => {
                    assert_eq!(frame.len(), FRAME_BYTES / 2);
                    frames += 1;
                }
                Chunk::Failed(error) => panic!("{error}"),
            }
        }
        // The video is 19 seconds long, one frame covers 20 ms.
        assert!((900..1000).contains(&frames), "{frames} frames");
    }

    /// Plays at real speed for a minute, to measure CPU and memory use.
    #[tokio::test]
    #[ignore]
    async fn paced_playback() {
        let mut player = Player::start(&track("aqz-KE-bpKQ"), None);
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(20));
        let mut frames = 0;
        while frames < 3000 {
            tick.tick().await;
            match player.chunks.try_recv() {
                Ok(Chunk::Frame(_)) => frames += 1,
                Ok(Chunk::Failed(error)) => panic!("{error}"),
                Err(mpsc::error::TryRecvError::Empty) => {}
                Err(mpsc::error::TryRecvError::Disconnected) => break,
            }
        }
        assert_eq!(frames, 3000);
    }
}

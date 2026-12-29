//! Sets the avatar: upload to the server, then announce its MD5 hash.

use std::iter;
use std::path::Path;

use anyhow::Result;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tsclientlib::messages::c2s;
use tsclientlib::{ChannelId, Connection, FiletransferHandle, OutCommandExt};

pub struct Avatar {
    data: Vec<u8>,
    hash: String,
    pending: Option<FiletransferHandle>,
}

impl Avatar {
    pub fn load(path: &Path) -> Option<Self> {
        let data = std::fs::read(path)
            .map_err(|error| eprintln!("cannot read avatar {}: {error}", path.display()))
            .ok()?;
        let hash = format!("{:x}", md5::compute(&data));
        Some(Self {
            data,
            hash,
            pending: None,
        })
    }

    /// Requests an upload unless the server already shows this picture.
    pub fn start(&mut self, con: &mut Connection) -> Result<()> {
        let state = con.get_state()?;
        let current = state
            .clients
            .get(&state.own_client)
            .map(|c| c.avatar_hash.as_str());
        if current == Some(self.hash.as_str()) {
            return Ok(());
        }
        let size = self.data.len() as u64;
        self.pending = Some(con.upload_file(ChannelId(0), "/avatar", None, size, true, false)?);
        Ok(())
    }

    pub fn is_pending(&self, handle: &FiletransferHandle) -> bool {
        self.pending.as_ref() == Some(handle)
    }

    /// Sends the file in the background and reports on `done` when it arrived.
    pub fn upload(&mut self, mut stream: tokio::net::TcpStream, done: mpsc::Sender<()>) {
        self.pending = None;
        let data = self.data.clone();
        tokio::spawn(async move {
            let sent = async {
                stream.write_all(&data).await?;
                stream.shutdown().await
            };
            match sent.await {
                Ok(()) => drop(done.send(()).await),
                Err(error) => eprintln!("avatar upload failed: {error}"),
            }
        });
    }

    pub fn announce(&self, con: &mut Connection) -> Result<()> {
        let mut update = con.get_state()?.client_update();
        update.avatar_hash = Some(self.hash.as_str().into());
        c2s::OutClientUpdateMessage::new(&mut iter::once(update)).send(con)?;
        println!("avatar set");
        Ok(())
    }
}

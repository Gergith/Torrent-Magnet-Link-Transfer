//! What the commands and the running server say to each other: one line of
//! JSON each way over a socket that only the same user can open.

use anyhow::{anyhow, Context, Result};
use linkrelay_core::Item;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

pub fn socket(data: &Path) -> PathBuf {
    data.join("control.sock")
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Status,
    OpenPairing,
    ClosePairing,
    Remove(Vec<String>),
    Retry(String),
    Unpair(String),
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Sender {
    pub key: String,
    pub name: String,
    pub online: bool,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Status {
    pub version: String,
    pub name: String,
    pub port: Option<u16>,
    pub handing_over: String,
    /// Files the torrent app hasn't taken from the watch folder.
    pub not_taken: usize,
    pub problem: Option<String>,
    pub senders: Vec<Sender>,
    pub pairing_code: Option<String>,
    pub addresses: Vec<String>,
    /// Oldest first.
    pub items: Vec<Item>,
}

pub type Reply = Result<Status, String>;

pub async fn ask(data: &Path, request: &Request) -> Result<Status> {
    let stream = UnixStream::connect(socket(data)).await.with_context(|| {
        format!(
            "Torrent Link Relay isn't running with its data in {}. Start it with `torrent-link-relay-server run`",
            data.display()
        )
    })?;
    let mut stream = BufReader::new(stream);
    send(stream.get_mut(), request).await?;
    let reply: Reply = receive(&mut stream).await?;
    reply.map_err(|e| anyhow!(e))
}

pub async fn send<T: Serialize>(stream: &mut UnixStream, message: &T) -> Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(stream.write_all(&line).await?)
}

pub async fn receive<T: for<'a> Deserialize<'a>>(stream: &mut BufReader<UnixStream>) -> Result<T> {
    let mut line = String::new();
    stream.take(64 * 1024 * 1024).read_line(&mut line).await?;
    serde_json::from_str(&line).context("Unexpected answer. Are both the same version?")
}

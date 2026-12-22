//! The encrypted connection. Noise XX gives each side the other's long-term
//! public key; the engine then accepts only keys it has paired with.

use crate::wire::Msg;
use anyhow::{bail, ensure, Context, Result};
use snow::{Builder, HandshakeState, TransportState};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;

const PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const MAX_PACKET: usize = 65535;
const TAG: usize = 16;
/// Enough for the control messages of a computer that is not paired yet.
const SMALL: usize = 8 * 1024;
/// Enough for the largest torrent file in base64.
const LARGE: usize = 48 * 1024 * 1024;

pub struct Keypair {
    pub private: Vec<u8>,
    pub public: Vec<u8>,
}

pub fn generate_keypair() -> Result<Keypair> {
    let k = Builder::new(PATTERN.parse()?).generate_keypair()?;
    Ok(Keypair { private: k.private, public: k.public })
}

pub struct Connection {
    pub reader: SecureReader,
    pub writer: SecureWriter,
    pub remote_key: Vec<u8>,
    /// Unique to this connection, so a pairing proof can't be relayed to another.
    pub handshake_hash: Vec<u8>,
}

/// `expected_key` stops the handshake before we reveal who we are, in case
/// some other machine answers at a remembered address.
pub async fn connect(mut stream: TcpStream, private_key: &[u8], expected_key: Option<&[u8]>) -> Result<Connection> {
    stream.set_nodelay(true)?;
    let mut hs = Builder::new(PATTERN.parse()?).local_private_key(private_key)?.build_initiator()?;
    write_handshake(&mut stream, &mut hs).await?;
    read_handshake(&mut stream, &mut hs).await?;
    if let Some(expected) = expected_key {
        ensure!(hs.get_remote_static() == Some(expected), "A different computer answered");
    }
    write_handshake(&mut stream, &mut hs).await?;
    finish(stream, hs)
}

pub async fn accept(mut stream: TcpStream, private_key: &[u8]) -> Result<Connection> {
    stream.set_nodelay(true)?;
    let mut hs = Builder::new(PATTERN.parse()?).local_private_key(private_key)?.build_responder()?;
    read_handshake(&mut stream, &mut hs).await?;
    write_handshake(&mut stream, &mut hs).await?;
    read_handshake(&mut stream, &mut hs).await?;
    finish(stream, hs)
}

fn finish(stream: TcpStream, hs: HandshakeState) -> Result<Connection> {
    let remote_key = hs.get_remote_static().context("No remote key")?.to_vec();
    let handshake_hash = hs.get_handshake_hash().to_vec();
    let state = Arc::new(Mutex::new(hs.into_transport_mode()?));
    let (r, w) = stream.into_split();
    Ok(Connection {
        reader: SecureReader {
            stream: r,
            state: state.clone(),
            max: SMALL,
            last_heard: Arc::new(Mutex::new(Instant::now())),
        },
        writer: SecureWriter { stream: w, state },
        remote_key,
        handshake_hash,
    })
}

async fn write_handshake(s: &mut TcpStream, hs: &mut HandshakeState) -> Result<()> {
    let mut buf = [0u8; 1024];
    let n = hs.write_message(&[], &mut buf)?;
    s.write_u16(n as u16).await?;
    s.write_all(&buf[..n]).await?;
    Ok(())
}

async fn read_handshake(s: &mut TcpStream, hs: &mut HandshakeState) -> Result<()> {
    let n = s.read_u16().await? as usize;
    ensure!(n <= 1024, "Unexpected data");
    let mut msg = vec![0u8; n];
    s.read_exact(&mut msg).await?;
    hs.read_message(&msg, &mut [0u8; 1024])?;
    Ok(())
}

pub struct SecureReader {
    stream: OwnedReadHalf,
    state: Arc<Mutex<TransportState>>,
    max: usize,
    last_heard: Arc<Mutex<Instant>>,
}

impl SecureReader {
    /// Call once the other side is known to be paired.
    pub fn allow_large_messages(&mut self) {
        self.max = LARGE;
    }

    /// When data last arrived, even in the middle of a large message.
    pub fn last_heard(&self) -> Arc<Mutex<Instant>> {
        self.last_heard.clone()
    }

    async fn packet(&mut self) -> Result<Vec<u8>> {
        let n = self.stream.read_u16().await? as usize;
        let mut enc = vec![0u8; n];
        self.stream.read_exact(&mut enc).await?;
        let mut plain = vec![0u8; n];
        let len = self.state.lock().unwrap().read_message(&enc, &mut plain)?;
        plain.truncate(len);
        *self.last_heard.lock().unwrap() = Instant::now();
        Ok(plain)
    }

    /// Not cancel safe: run it in a task of its own rather than in `select!`.
    pub(crate) async fn recv(&mut self) -> Result<Msg> {
        let first = self.packet().await?;
        ensure!(first.len() >= 4, "Unexpected data");
        let total = u32::from_be_bytes(first[..4].try_into()?) as usize;
        ensure!(total <= self.max, "Message is too large");
        let mut body = first[4..].to_vec();
        while body.len() < total {
            let more = self.packet().await?;
            ensure!(!more.is_empty(), "Unexpected data");
            body.extend(more);
        }
        if body.len() != total {
            bail!("Unexpected data");
        }
        Ok(serde_json::from_slice(&body)?)
    }
}

pub struct SecureWriter {
    stream: OwnedWriteHalf,
    state: Arc<Mutex<TransportState>>,
}

impl SecureWriter {
    pub(crate) async fn send(&mut self, msg: &Msg) -> Result<()> {
        let body = serde_json::to_vec(msg)?;
        let mut plain = (body.len() as u32).to_be_bytes().to_vec();
        plain.extend(body);
        for chunk in plain.chunks(MAX_PACKET - TAG) {
            let mut enc = vec![0u8; chunk.len() + TAG + 2];
            let n = self.state.lock().unwrap().write_message(chunk, &mut enc[2..])?;
            enc[..2].copy_from_slice(&(n as u16).to_be_bytes());
            self.stream.write_all(&enc[..n + 2]).await?;
        }
        Ok(())
    }
}

//! The WebSocket to the brain, and an in-memory pair for tests.
//!
//! The skeleton speaks plain `ws://` to a brain on this machine only
//! (127.0.0.1, ::1 or localhost). A remote brain over `wss://` is a later,
//! opt-in step.

use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::protocol::SESSION_PATH;

/// Maximum incoming WebSocket message / frame size (matches the brain's 8 MiB limit).
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
const CLOSE_TIMEOUT: Duration = Duration::from_millis(250);

fn ws_config(max_bytes: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(max_bytes))
        .max_frame_size(Some(max_bytes))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Text(String),
    Binary(Vec<u8>),
    Closed,
}

pub trait Transport {
    fn send_text(&mut self, text: String) -> Result<(), String>;
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String>;
    /// None when nothing arrived within `timeout`.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String>;
}

/// Parse `ws://HOST:PORT/v1/session` and refuse anything that is not loopback.
pub fn loopback_addr(url: &str) -> Result<SocketAddr, String> {
    let rest = url
        .strip_prefix("ws://")
        .ok_or("only ws:// to a local brain is supported")?;
    let (authority, path) = rest
        .split_once('/')
        .map(|(a, p)| (a, format!("/{p}")))
        .unwrap_or((rest, String::new()));
    if path != SESSION_PATH {
        return Err(format!("brain URL must end in {SESSION_PATH}"));
    }
    if authority.contains('@') {
        return Err("no credentials in the brain URL".into());
    }
    let addrs: Vec<SocketAddr> = authority
        .to_socket_addrs()
        .map_err(|e| format!("bad brain address: {e}"))?
        .collect();
    let addr = addrs.first().copied().ok_or("bad brain address")?;
    if !addrs.iter().all(|a| a.ip().is_loopback()) {
        return Err("the brain must be on this machine (loopback)".into());
    }
    Ok(addr)
}

pub struct WsTransport {
    ws: WebSocket<TcpStream>,
}

impl WsTransport {
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, String> {
        Self::connect_with_limit(url, timeout, MAX_MESSAGE_BYTES)
    }

    fn connect_with_limit(url: &str, timeout: Duration, max_bytes: usize) -> Result<Self, String> {
        let addr = loopback_addr(url)?;
        let stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("cannot reach the brain: {e}"))?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        let (ws, _resp) = tungstenite::client::client_with_config(url, stream, Some(ws_config(max_bytes)))
            .map_err(|e| format!("handshake failed: {e}"))?;
        Ok(WsTransport { ws })
    }
}

impl Drop for WsTransport {
    fn drop(&mut self) {
        let _ = self.ws.get_mut().set_write_timeout(Some(CLOSE_TIMEOUT));
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
    }
}

impl Transport for WsTransport {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.ws.send(Message::text(text)).map_err(|e| e.to_string())
    }
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.ws.send(Message::binary(bytes)).map_err(|e| e.to_string())
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        let deadline = Instant::now() + timeout.max(Duration::from_millis(1));
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            self.ws
                .get_mut()
                .set_read_timeout(Some(remaining))
                .map_err(|e| e.to_string())?;
            return match self.ws.read() {
                Ok(Message::Text(t)) => Ok(Some(Incoming::Text(t.as_str().to_string()))),
                Ok(Message::Binary(b)) => Ok(Some(Incoming::Binary(b.to_vec()))),
                Ok(Message::Close(_)) => Ok(Some(Incoming::Closed)),
                Ok(_) => continue, // ping/pong: bounded by overall `deadline`
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    Ok(None)
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    Ok(Some(Incoming::Closed))
                }
                Err(e) => Err(e.to_string()),
            };
        }
    }
}

/// One end of an in-memory connection.
pub struct MemTransport {
    tx: Sender<Incoming>,
    rx: Receiver<Incoming>,
}

/// (client end, brain end).
pub fn mem_pair() -> (MemTransport, MemTransport) {
    let (a_tx, a_rx) = channel();
    let (b_tx, b_rx) = channel();
    (MemTransport { tx: a_tx, rx: b_rx }, MemTransport { tx: b_tx, rx: a_rx })
}

impl Transport for MemTransport {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.tx.send(Incoming::Text(text)).map_err(|_| "peer gone".into())
    }
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.tx.send(Incoming::Binary(bytes)).map_err(|_| "peer gone".into())
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        match self.rx.recv_timeout(timeout) {
            Ok(m) => Ok(Some(m)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Ok(Some(Incoming::Closed)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_brains() {
        assert!(loopback_addr("ws://127.0.0.1:8765/v1/session").is_ok());
        assert!(loopback_addr("ws://[::1]:8765/v1/session").is_ok());
        assert!(loopback_addr("ws://10.0.0.2:8765/v1/session").is_err());
        assert!(loopback_addr("ws://8.8.8.8:80/v1/session").is_err());
        assert!(loopback_addr("wss://127.0.0.1:8765/v1/session").is_err());
        assert!(loopback_addr("ws://127.0.0.1:8765/other").is_err());
        let with_credentials = format!("ws://user{}127.0.0.1:8765/v1/session", '@');
        assert!(loopback_addr(&with_credentials).is_err());
    }

    #[test]
    fn ws_drop_sends_close_frame() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            matches!(ws.read(), Ok(Message::Close(_)))
        });
        let url = format!("ws://{addr}{SESSION_PATH}");
        let client = WsTransport::connect(&url, Duration::from_secs(2)).unwrap();
        drop(client);
        assert!(server.join().unwrap(), "server must observe a Close frame on drop");
    }

    #[test]
    fn ws_rejects_oversized_frame() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let _ = ws.send(Message::binary(vec![0u8; 2048]));
            let _ = ws.flush();
            std::thread::sleep(Duration::from_millis(50));
        });
        let url = format!("ws://{addr}{SESSION_PATH}");
        let mut client = WsTransport::connect_with_limit(&url, Duration::from_secs(2), 1024).unwrap();
        let err = client.recv(Duration::from_secs(2)).unwrap_err();
        assert!(
            err.to_lowercase().contains("too long") || err.to_lowercase().contains("space"),
            "{err}"
        );
        let _ = server.join();
    }

    #[test]
    fn ws_recv_deadline_bounds_ping_flood() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_bg = std::sync::Arc::clone(&stop);
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            while !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
                if ws.send(Message::Ping(vec![1].into())).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let url = format!("ws://{addr}{SESSION_PATH}");
        let mut client = WsTransport::connect(&url, Duration::from_secs(2)).unwrap();
        let started = Instant::now();
        let res = client.recv(Duration::from_millis(120)).unwrap();
        let elapsed = started.elapsed();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        drop(client);
        let _ = server.join();
        assert_eq!(res, None);
        assert!(elapsed < Duration::from_secs(1), "recv exceeded deadline: {elapsed:?}");
    }
}

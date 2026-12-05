//! The live socket: another device's change shows here within a couple of seconds.
//!
//! A std thread (the app has no async runtime) holds a blocking WebSocket to `live::ws_url(api base)` with the
//! session token in the query. Frames go through `live::parse`; vault events are coalesced (one batch per
//! 300 ms) and handed to the app, which pulls that vault on its worker. A dropped socket reconnects with
//! `live::backoff_ms`. The handle stops and joins the thread when dropped (lock, sign-out, quit). Frames carry
//! ids and counters only, never item data. The socket state is not shown anywhere.

use std::collections::HashMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use beebeeb_pass::live::{self, LiveKind};
use tungstenite::Message;
use uuid::Uuid;

/// Burst window: events within it become one batch.
const COALESCE: Duration = Duration::from_millis(300);
/// How often the reader wakes to look at the stop flag and the batch deadline.
const TICK: Duration = Duration::from_millis(100);
const CONNECT: Duration = Duration::from_secs(5);

/// Vault changes seen in one burst: the highest revision per vault.
pub type Batch = Vec<(Uuid, u64)>;

/// What the app gives the thread: a fresh token per connect, and where batches go.
pub struct Hooks {
    pub token: Box<dyn Fn() -> Option<String> + Send>,
    pub deliver: Box<dyn Fn(Batch) + Send>,
}

pub struct Live {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Live {
    /// Start the thread for `api_base` (the `.../api` root). `None` if the thread cannot start.
    pub fn start(api_base: &str, hooks: Hooks) -> Option<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, url) = (stop.clone(), live::ws_url(api_base));
        let thread = std::thread::Builder::new()
            .name("pass-live".into())
            .spawn(move || run(&url, &hooks, &flag))
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Collects vault events until the burst window closes.
#[derive(Default)]
struct Burst {
    since: Option<Instant>,
    seen: HashMap<Uuid, u64>,
}

impl Burst {
    fn add(&mut self, vault: Uuid, revision: u64, now: Instant) {
        self.since.get_or_insert(now);
        let r = self.seen.entry(vault).or_insert(0);
        *r = (*r).max(revision);
    }

    /// The batch, once the window since the first event has passed.
    fn due(&mut self, now: Instant) -> Option<Batch> {
        let since = self.since?;
        if now.duration_since(since) < COALESCE {
            return None;
        }
        self.since = None;
        Some(self.seen.drain().collect())
    }
}

fn run(url: &str, hooks: &Hooks, stop: &AtomicBool) {
    let mut attempt = 0u32;
    while !stop.load(Ordering::Relaxed) {
        if let Some(token) = (hooks.token)()
            && session(url, &token, hooks, stop)
        {
            attempt = 0;
        }
        // Back off in short slices so a stop is never kept waiting.
        let until = Instant::now() + Duration::from_millis(live::backoff_ms(attempt));
        attempt = attempt.saturating_add(1);
        while Instant::now() < until && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// One connection. True when it came up (so the backoff restarts), false when it never did.
fn session(url: &str, token: &str, hooks: &Hooks, stop: &AtomicBool) -> bool {
    let Some((mut ws, tcp)) = connect(url, token) else {
        return false;
    };
    let _ = tcp.set_read_timeout(Some(TICK));
    let mut burst = Burst::default();
    while !stop.load(Ordering::Relaxed) {
        match ws.read() {
            Ok(Message::Text(text)) => {
                if let Some(ev) = live::parse(text.as_str())
                    && let LiveKind::Vault { revision } = ev.kind
                {
                    burst.add(ev.vault_id, revision, Instant::now());
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
        if let Some(batch) = burst.due(Instant::now()) {
            (hooks.deliver)(batch);
        }
    }
    let _ = ws.close(None);
    true
}

type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>;

fn connect(url: &str, token: &str) -> Option<(Socket, TcpStream)> {
    let full = format!("{url}?token={token}");
    let uri: tungstenite::http::Uri = url.parse().ok()?;
    let host = uri.host()?;
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    let addr = (host, port).to_socket_addrs().ok()?.next()?;
    let tcp = TcpStream::connect_timeout(&addr, CONNECT).ok()?;
    // The handshake gets a generous timeout; the read loop tightens it afterwards.
    tcp.set_read_timeout(Some(CONNECT)).ok()?;
    tcp.set_write_timeout(Some(CONNECT)).ok()?;
    let keep = tcp.try_clone().ok()?;
    let (ws, _) = tungstenite::client_tls(full.as_str(), tcp).ok()?;
    Some((ws, keep))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_becomes_one_batch_with_the_highest_revision() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        let mut burst = Burst::default();
        burst.add(a, 3, t0);
        burst.add(a, 5, t0 + Duration::from_millis(50));
        burst.add(b, 2, t0 + Duration::from_millis(100));
        assert!(burst.due(t0 + Duration::from_millis(299)).is_none());
        let mut batch = burst.due(t0 + Duration::from_millis(300)).unwrap();
        batch.sort();
        let mut want = vec![(a, 5), (b, 2)];
        want.sort();
        assert_eq!(batch, want);
        assert!(burst.due(t0 + Duration::from_secs(5)).is_none());
    }
}

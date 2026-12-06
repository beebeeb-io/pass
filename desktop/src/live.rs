//! The live socket: another device's change shows here within a couple of seconds.
//!
//! A std thread (the app has no async runtime) holds a blocking WebSocket to `live::ws_url(api base)` with the
//! session token in the query. Frames go through `live::parse`; vault events are coalesced (one batch per
//! 300 ms) and handed to the app, which pulls that vault on its worker. Every connect (the first and each
//! reconnect) also tells the app to pull all its vaults, so a change missed while asleep, offline or across a
//! 1012 resync close appears. A socket silent for `IDLE` (half-open after sleep) is dropped. A dropped socket
//! reconnects with `live::backoff_ms`. Dropping the handle signals the thread and detaches it: the UI thread
//! never waits on the network (lock, sign-out, quit). Frames carry ids and counters only, never item data.
//! The socket state is not shown anywhere.

use std::collections::HashMap;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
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
/// No frame (data, ping or pong) for this long: the socket is taken for dead and reconnected.
const IDLE: Duration = Duration::from_secs(75);

/// Vault changes seen in one burst: the highest revision per vault.
pub type Batch = Vec<(Uuid, u64)>;

/// What the app gives the thread: a fresh token per connect, where batches go, and what to do on each
/// (re)connect (pull everything: events sent while the socket was down are not replayed).
pub struct Hooks {
    pub token: Box<dyn Fn() -> Option<String> + Send>,
    pub deliver: Box<dyn Fn(Batch) + Send>,
    pub connected: Box<dyn Fn() + Send>,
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
            .spawn(move || run(&url, &hooks, &flag, IDLE))
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// Signal the thread and let it go: it sees the flag within a tick (or a connect timeout) and ends on its
    /// own. Never joined, so a lock or sign-out on the UI thread does not wait on a socket.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        drop(self.thread.take());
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

fn run(url: &str, hooks: &Hooks, stop: &AtomicBool, idle: Duration) {
    let mut attempt = 0u32;
    while !stop.load(Ordering::Relaxed) {
        if let Some(token) = (hooks.token)()
            && session(url, &token, hooks, stop, idle)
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
fn session(url: &str, token: &str, hooks: &Hooks, stop: &AtomicBool, idle: Duration) -> bool {
    let Some((mut ws, tcp)) = connect(url, token, stop) else {
        return false;
    };
    let _ = tcp.set_read_timeout(Some(TICK));
    if stop.load(Ordering::Relaxed) {
        return true;
    }
    (hooks.connected)();
    let mut burst = Burst::default();
    let mut heard = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let read = ws.read();
        if read.is_ok() {
            heard = Instant::now();
        }
        match read {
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
        let now = Instant::now();
        if let Some(batch) = burst.due(now) {
            (hooks.deliver)(batch);
        }
        if now.duration_since(heard) >= idle {
            break;
        }
    }
    let _ = ws.close(None);
    true
}

type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>;

fn connect(url: &str, token: &str, stop: &AtomicBool) -> Option<(Socket, TcpStream)> {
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
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    let tcp = first_reachable(&addrs, stop)?;
    // The handshake gets a generous timeout; the read loop tightens it afterwards.
    tcp.set_read_timeout(Some(CONNECT)).ok()?;
    tcp.set_write_timeout(Some(CONNECT)).ok()?;
    let keep = tcp.try_clone().ok()?;
    let (ws, _) = tungstenite::client_tls(full.as_str(), tcp).ok()?;
    Some((ws, keep))
}

/// Try each resolved address in order (IPv6 and IPv4, as ureq does) until one answers.
fn first_reachable(addrs: &[SocketAddr], stop: &AtomicBool) -> Option<TcpStream> {
    addrs
        .iter()
        .take_while(|_| !stop.load(Ordering::Relaxed))
        .find_map(|a| TcpStream::connect_timeout(a, CONNECT).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    /// A thread running `run` against `url`, counting connects; stopped and joined by `finish`.
    fn client(url: String, idle: Duration) -> (Arc<AtomicBool>, Arc<AtomicUsize>, JoinHandle<()>) {
        let (stop, connects) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
        );
        let (flag, n) = (stop.clone(), connects.clone());
        let t = std::thread::spawn(move || {
            let hooks = Hooks {
                token: Box::new(|| Some("tok".into())),
                deliver: Box::new(|_| {}),
                connected: Box::new(move || {
                    n.fetch_add(1, Ordering::SeqCst);
                }),
            };
            run(&url, &hooks, &flag, idle);
        });
        (stop, connects, t)
    }

    fn wait_for(what: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !what() {
            assert!(Instant::now() < until, "timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn every_connect_and_reconnect_asks_for_a_full_pull() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/v1/pass/live", listener.local_addr().unwrap());
        // The server takes two connections and closes each at once (a 1012 resync close, a restart).
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (tcp, _) = listener.accept().unwrap();
                let mut ws = tungstenite::accept(tcp).unwrap();
                let _ = ws.close(None);
                let _ = ws.flush();
            }
            listener
        });
        let (stop, connects, t) = client(url, IDLE);
        wait_for(|| connects.load(Ordering::SeqCst) >= 2);
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        drop(server.join().unwrap());
    }

    #[test]
    fn a_silent_socket_is_dropped_and_reconnected() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/v1/pass/live", listener.local_addr().unwrap());
        // The server accepts and then says nothing, holding every socket open (half-open after sleep).
        let held = Arc::new(Mutex::new(Vec::new()));
        let keep = held.clone();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((tcp, _)) = listener.accept() else {
                    return;
                };
                if let Ok(ws) = tungstenite::accept(tcp) {
                    keep.lock().unwrap().push(ws);
                }
            }
        });
        let (stop, connects, t) = client(url, Duration::from_millis(300));
        wait_for(|| connects.load(Ordering::SeqCst) >= 2);
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        held.lock().unwrap().clear();
    }

    #[test]
    fn an_unreachable_first_address_falls_through_to_the_next() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let good = listener.local_addr().unwrap();
        // A port nothing listens on: bind one, read its number, close it.
        let dead = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let stop = AtomicBool::new(false);
        let tcp = first_reachable(&[dead, good], &stop).expect("the second address answers");
        assert_eq!(tcp.peer_addr().unwrap(), good);
        assert!(first_reachable(&[dead], &stop).is_none());
    }

    #[test]
    fn stop_does_not_wait_for_the_thread() {
        let mut live = Live::start(
            "http://127.0.0.1:9/api",
            Hooks {
                token: Box::new(|| {
                    std::thread::sleep(Duration::from_secs(2));
                    None
                }),
                deliver: Box::new(|_| {}),
                connected: Box::new(|| {}),
            },
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let t0 = Instant::now();
        live.stop();
        assert!(t0.elapsed() < Duration::from_millis(500));
    }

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

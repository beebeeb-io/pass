//! Waits out the server's write limit (300 Pass writes per user per sliding minute, `429 {"retry_after": 60, ...}`)
//! for a job of many small calls. The refused call is sent again; the person sees the wait and can end it.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::error::TransportError;
use crate::http::HttpDriver;

/// Wait when a 429 names no `retry_after`, and the longest wait honoured.
pub const DEFAULT_RETRY: u64 = 60;
const MAX_RETRY: u64 = 300;
/// One call refused this many times in a row: the refusal goes to the caller.
const MAX_REFUSALS: u32 = 6;

/// Seconds the body of a 429 asks to wait.
pub fn retry_after(body: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("retry_after").and_then(serde_json::Value::as_u64))
        .unwrap_or(DEFAULT_RETRY)
        .clamp(1, MAX_RETRY)
}

/// The wait of a running job, shared with the screen. No call here blocks on the job.
#[derive(Default)]
pub struct Waiting {
    left: AtomicU64,
    stopped: AtomicBool,
    tick: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Waiting {
    /// Seconds until the job goes on; 0 when it is not waiting.
    pub fn left(&self) -> u64 {
        self.left.load(Ordering::Relaxed)
    }

    /// Ends the job: nothing more is sent, and the call that waits fails with the server's refusal.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    /// A new job begins: an earlier [`Self::stop`] no longer counts.
    pub fn start(&self) {
        self.stopped.store(false, Ordering::Relaxed);
    }

    /// Called whenever [`Self::left`] changes. The first one set stays.
    pub fn on_tick(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.tick.set(Box::new(f));
    }

    fn show(&self, secs: u64) {
        if self.left.swap(secs, Ordering::Relaxed) != secs
            && let Some(f) = self.tick.get()
        {
            f();
        }
    }

    /// `false`: stopped.
    fn wait(&self, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() || self.stopped.load(Ordering::Relaxed) {
                break;
            }
            self.show(left.as_secs() + 1);
            std::thread::sleep(left.min(Duration::from_millis(200)));
        }
        self.show(0);
        !self.stopped.load(Ordering::Relaxed)
    }
}

/// `driver`, but a 429 is waited out. Blocks its thread while it waits.
pub struct Patient<D> {
    driver: D,
    waiting: Arc<Waiting>,
}

impl<D: HttpDriver> Patient<D> {
    /// For one job: an earlier [`Waiting::stop`] no longer counts.
    pub fn new(driver: D, waiting: Arc<Waiting>) -> Self {
        waiting.start();
        Self { driver, waiting }
    }

    /// For a job the caller began with [`Waiting::start`]: a stop since then counts, also one before its first call.
    pub fn started(driver: D, waiting: Arc<Waiting>) -> Self {
        Self { driver, waiting }
    }

    /// Whether to send the call again after its answer `status`, refused `refusals` times before.
    fn again(&self, status: u16, body: &[u8], refusals: &mut u32) -> bool {
        if status != 429 {
            return false;
        }
        *refusals += 1;
        *refusals < MAX_REFUSALS
            && self
                .waiting
                .wait(retry_after(&String::from_utf8_lossy(body)))
    }

    fn stopped(&self) -> Option<(u16, String)> {
        let stopped = self.waiting.stopped.load(Ordering::Relaxed);
        stopped.then(|| (429, r#"{"error":"rate_limited"}"#.to_string()))
    }
}

impl<D: HttpDriver> HttpDriver for Patient<D> {
    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, String), TransportError> {
        let mut refusals = 0;
        loop {
            if let Some(end) = self.stopped() {
                return Ok(end);
            }
            let (status, text) = self.driver.request(method, path, body.clone()).await?;
            if !self.again(status, text.as_bytes(), &mut refusals) {
                return Ok((status, text));
            }
        }
    }

    async fn request_bytes(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        content_type: Option<&str>,
    ) -> Result<(u16, Vec<u8>), TransportError> {
        let mut refusals = 0;
        loop {
            if let Some((status, text)) = self.stopped() {
                return Ok((status, text.into_bytes()));
            }
            let (status, bytes) = self
                .driver
                .request_bytes(method, path, body.clone(), content_type)
                .await?;
            if !self.again(status, &bytes, &mut refusals) {
                return Ok((status, bytes));
            }
        }
    }
}

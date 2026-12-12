//! The per-user local channel between the host and the app.

use std::io::{self, Read, Write};

use crate::Peer;

#[cfg(unix)]
pub mod peer;
#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
pub mod windows;

#[cfg(unix)]
pub use unix::Unix as Platform;
#[cfg(windows)]
pub use windows::Windows as Platform;

#[cfg(unix)]
pub(crate) use unix::default_endpoint;
#[cfg(windows)]
pub(crate) use windows::default_endpoint;

/// One accepted or connected connection. `try_clone` gives a second handle so one thread can read
/// while another writes.
pub trait Stream: Read + Write + Send + Sized + 'static {
    fn try_clone(&self) -> io::Result<Self>;
    /// Process id and image path of the other end.
    fn peer(&self) -> io::Result<Peer>;
}

pub trait Listener: Send {
    type Stream: Stream;
    /// Block until a client connects.
    fn accept(&self) -> io::Result<Self::Stream>;
}

/// The platform transport plus the platform's at-rest protection (DPAPI user scope on Windows).
pub trait Ipc {
    type Stream: Stream;
    type Listener: Listener<Stream = Self::Stream>;
    /// Claim the endpoint. Fails when another process already owns it.
    fn listen(name: &str) -> io::Result<Self::Listener>;
    fn connect(name: &str) -> io::Result<Self::Stream>;
    fn protect(plain: &[u8]) -> io::Result<Vec<u8>>;
    fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>>;
}

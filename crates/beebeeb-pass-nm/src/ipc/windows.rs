//! Windows transport: a per-user named pipe (current user's DACL only, first instance owned, remote
//! clients refused), overlapped I/O so one thread can read while another writes, peer image lookup,
//! DPAPI user-scope protection and WinVerifyTrust.

use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_HANDLE_EOF, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, HANDLE, HLOCAL, INVALID_HANDLE_VALUE,
    LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{
    CERT_X500_NAME_STR, CRYPT_INTEGER_BLOB, CertNameToStrW, CryptProtectData, CryptUnprotectData,
    X509_ASN_ENCODING,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR};

use super::{Ipc, Listener, Stream};
use crate::Peer;
use crate::trust::Trust;

pub struct Windows;

/// A kernel handle closed on drop. The handles used here are safe to share between threads.
struct Handle(HANDLE);
// SAFETY: a kernel handle is just an id; the calls made with it are thread-safe.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn io_err(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error((e.code().0 as u32 & 0xFFFF) as i32)
}

fn win32_code(e: &windows::core::Error) -> u32 {
    e.code().0 as u32 & 0xFFFF
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn current_user_sid() -> io::Result<String> {
    // SAFETY: standard token query; buffers are sized by the first call.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).map_err(io_err)?;
        let token = Handle(token);
        let mut len = 0u32;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        )
        .map_err(io_err)?;
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s).map_err(io_err)?;
        let out = s
            .to_string()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
        let _ = LocalFree(Some(HLOCAL(s.0.cast())));
        out
    }
}

pub(crate) fn default_endpoint() -> String {
    // The SID is part of the name, so another user's app cannot squat ours. If the lookup fails the
    // name is unusable on purpose: listen/connect then fail instead of using a shared name.
    match current_user_sid() {
        Ok(sid) => format!(r"\\.\pipe\io.beebeeb.pass.{sid}"),
        Err(_) => r"\\.\pipe\io.beebeeb.pass.unknown-user".to_string(),
    }
}

struct Event(HANDLE);
impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: plain event creation.
        unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
            .map(Event)
            .map_err(io_err)
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: we own the event.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn is_eof(code: u32) -> bool {
    [
        ERROR_BROKEN_PIPE,
        ERROR_HANDLE_EOF,
        ERROR_PIPE_NOT_CONNECTED,
        ERROR_NO_DATA,
    ]
    .iter()
    .any(|e| e.0 == code)
}

/// Run one overlapped operation to completion. Every call has its own event, so a read and a write
/// on the same pipe from two threads do not serialize.
fn overlapped(
    h: HANDLE,
    start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
) -> io::Result<usize> {
    let ev = Event::new()?;
    let mut ov = OVERLAPPED {
        hEvent: ev.0,
        ..Default::default()
    };
    match start(&mut ov) {
        Ok(()) => {}
        Err(e) if win32_code(&e) == ERROR_IO_PENDING.0 => {}
        Err(e) if is_eof(win32_code(&e)) => return Ok(0),
        Err(e) => return Err(io_err(e)),
    }
    let mut n = 0u32;
    // SAFETY: `ov` outlives the operation: we wait for it here.
    match unsafe { GetOverlappedResult(h, &ov, &mut n, true) } {
        Ok(()) => Ok(n as usize),
        Err(e) if is_eof(win32_code(&e)) => Ok(0),
        Err(e) => Err(io_err(e)),
    }
}

/// Which end of the pipe a connection holds. Fixed when the connection is made: the app listens
/// (server end), the native host connects (client end).
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Server,
    Client,
}

pub struct PipeConn(Arc<Handle>, End);

impl Read for PipeConn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let h = self.0.0;
        // SAFETY: `buf` stays alive and untouched until `overlapped` has waited for completion.
        overlapped(h, |ov| unsafe { ReadFile(h, Some(buf), None, Some(ov)) })
    }
}

impl Write for PipeConn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let h = self.0.0;
        // SAFETY: as for read.
        let n = overlapped(h, |ov| unsafe { WriteFile(h, Some(buf), None, Some(ov)) })?;
        if n == 0 {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(n)
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn image_path(pid: u32) -> io::Result<PathBuf> {
    // SAFETY: query-limited open, buffer sized to the longest extended path.
    unsafe {
        let p = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(io_err)?);
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        QueryFullProcessImageNameW(p.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
            .map_err(io_err)?;
        Ok(PathBuf::from(String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

impl Stream for PipeConn {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(PipeConn(self.0.clone(), self.1))
    }

    /// The other end: for a server-side connection the client process, for a client-side one the
    /// server process.
    ///
    /// Both queries succeed on either handle (on the client end the client query returns our own
    /// pid), so the call is picked by the end we hold, never by which one fails.
    fn peer(&self) -> io::Result<Peer> {
        let mut pid = 0u32;
        // SAFETY: valid pipe handle and out pointer.
        match self.1 {
            End::Server => unsafe { GetNamedPipeClientProcessId(self.0.0, &mut pid) },
            End::Client => unsafe { GetNamedPipeServerProcessId(self.0.0, &mut pid) },
        }
        .map_err(io_err)?;
        Ok(Peer {
            pid,
            exe: image_path(pid)?,
        })
    }
}

/// Our own mark: the pipe's DACL grants the current user only (and system access is not added).
fn create_instance(name: &str, first: bool) -> io::Result<Handle> {
    let sid = current_user_sid()?;
    let sddl = wide(&format!("D:P(A;;GA;;;{sid})"));
    let name = wide(name);
    // SAFETY: the descriptor is allocated by the call, used for CreateNamedPipeW, then freed.
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(io_err)?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let mut flags = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let h = CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            flags,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            Some(&sa),
        );
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Handle(h))
    }
}

pub struct PipeListener {
    name: String,
    next: Mutex<Option<Handle>>,
}

impl Listener for PipeListener {
    type Stream = PipeConn;

    fn accept(&self) -> io::Result<PipeConn> {
        let inst = self
            .next
            .lock()
            .map_err(|_| io::Error::other("poisoned"))?
            .take()
            .map_or_else(|| create_instance(&self.name, false), Ok)?;
        let h = inst.0;
        // SAFETY: overlapped connect, waited for in `overlapped`.
        let r = overlapped(h, |ov| unsafe { ConnectNamedPipe(h, Some(ov)) });
        match r {
            Ok(_) => {}
            // A client that connected between CreateNamedPipe and ConnectNamedPipe.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED.0 as i32) => {}
            Err(e) => return Err(e),
        }
        // Ready the next instance before handing this one out, so no client sees the name vanish.
        *self.next.lock().map_err(|_| io::Error::other("poisoned"))? =
            Some(create_instance(&self.name, false)?);
        Ok(PipeConn(Arc::new(inst), End::Server))
    }
}

impl Ipc for Windows {
    type Stream = PipeConn;
    type Listener = PipeListener;

    fn listen(name: &str) -> io::Result<PipeListener> {
        // FILE_FLAG_FIRST_PIPE_INSTANCE: fails when anyone already owns the name.
        let first = create_instance(name, true)?;
        Ok(PipeListener {
            name: name.to_string(),
            next: Mutex::new(Some(first)),
        })
    }

    fn connect(name: &str) -> io::Result<PipeConn> {
        let w = wide(name);
        // SAFETY: plain open of an existing pipe; SQOS identification stops the server from
        // impersonating us.
        let h = unsafe {
            CreateFileW(
                PCWSTR(w.as_ptr()),
                0xC000_0000, // GENERIC_READ | GENERIC_WRITE
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        }
        .map_err(io_err)?;
        Ok(PipeConn(Arc::new(Handle(h)), End::Client))
    }

    fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
        crypt(plain, true)
    }

    fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>> {
        crypt(sealed, false)
    }
}

/// Domain separation for DPAPI: another app running as the same user does not know it.
const ENTROPY: &[u8] = b"beebeeb/pass/browser/v1";

fn crypt(data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: blobs point at live buffers; the output buffer is LocalAlloc'd by the call and freed here.
    unsafe {
        // Flags 0 = user scope.
        if protect {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&entropy),
                None,
                None,
                0,
                &mut out,
            )
        } else {
            CryptUnprotectData(&input, None, Some(&entropy), None, None, 0, &mut out)
        }
        .map_err(io_err)?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(v)
    }
}

/// Names of the processes above this one, nearest first (the browser may start the host through
/// cmd.exe). Display only.
pub fn parent_chain_names() -> Vec<String> {
    let mut procs: Vec<(u32, u32, String)> = Vec::new();
    // SAFETY: standard Toolhelp walk; the entry's size field is set before the first call.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Vec::new();
        };
        let snap = Handle(snap);
        let mut e = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap.0, &mut e).is_ok();
        while ok {
            procs.push((
                e.th32ProcessID,
                e.th32ParentProcessID,
                from_wide(&e.szExeFile),
            ));
            ok = Process32NextW(snap.0, &mut e).is_ok();
        }
    }
    let mut chain = Vec::new();
    let mut pid = std::process::id();
    // Bounded: pids can be reused, so a cycle is possible.
    for _ in 0..16 {
        let Some(ppid) = procs.iter().find(|p| p.0 == pid).map(|p| p.1) else {
            break;
        };
        let Some(parent) = procs.iter().find(|p| p.0 == ppid) else {
            break;
        };
        chain.push(parent.2.clone());
        pid = ppid;
    }
    chain
}

/// WinVerifyTrust on `path`, then the signer's subject against `publisher`.
pub(crate) fn verify_authenticode(path: &Path, publisher: &str) -> Trust {
    let file = wide_path(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(file.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `data`, `info` and `file` outlive both calls; the state is closed below on every path.
    unsafe {
        let status = WinVerifyTrust(
            windows::Win32::Foundation::HWND(INVALID_HANDLE_VALUE.0),
            &mut action,
            (&raw mut data).cast::<c_void>(),
        );
        let result = if status != 0 {
            Trust::BadSignature(format!("WinVerifyTrust {status:#x}"))
        } else {
            match signer_subject(data.hWVTStateData) {
                Some(subject) if crate::trust::subject_matches(&subject, publisher) => {
                    Trust::Trusted
                }
                Some(_) => Trust::BadSignature("signed by another publisher".into()),
                None => Trust::BadSignature("no signer certificate".into()),
            }
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(
            windows::Win32::Foundation::HWND(INVALID_HANDLE_VALUE.0),
            &mut action,
            (&raw mut data).cast::<c_void>(),
        );
        result
    }
}

/// Subject of the leaf (signing) certificate of the first signer, as `CN=..., O=..., ...`.
///
/// # Safety
/// `state` must be the live `hWVTStateData` of a successful `WTD_STATEACTION_VERIFY`.
unsafe fn signer_subject(state: HANDLE) -> Option<String> {
    unsafe {
        let prov = WTHelperProvDataFromStateData(state);
        if prov.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
        if signer.is_null() {
            return None;
        }
        let cert = WTHelperGetProvCertFromChain(signer, 0);
        if cert.is_null() || (*cert).pCert.is_null() {
            return None;
        }
        let info = (*(*cert).pCert).pCertInfo;
        if info.is_null() {
            return None;
        }
        let subject = &(*info).Subject;
        let n = CertNameToStrW(X509_ASN_ENCODING, subject, CERT_X500_NAME_STR, None);
        if n <= 1 {
            return None;
        }
        let mut buf = vec![0u16; n as usize];
        CertNameToStrW(
            X509_ASN_ENCODING,
            subject,
            CERT_X500_NAME_STR,
            Some(&mut buf),
        );
        Some(from_wide(&buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trust;

    fn unique_pipe() -> String {
        let base = default_endpoint();
        format!("{base}.test{}", std::process::id())
    }

    #[test]
    fn second_listener_on_the_same_name_fails() {
        let name = unique_pipe();
        let _first = Windows::listen(&name).unwrap();
        assert!(Windows::listen(&name).is_err());
    }

    #[test]
    fn connect_accept_frames_and_peer() {
        let name = unique_pipe() + "b";
        let l = Windows::listen(&name).unwrap();
        let t = std::thread::spawn(move || l.accept().unwrap());
        let mut c = Windows::connect(&name).unwrap();
        let mut s = t.join().unwrap();
        crate::frame::write(&mut c, b"ping").unwrap();
        assert_eq!(crate::frame::read(&mut s).unwrap().unwrap(), b"ping");
        // Reader and writer at once on one connection (no serialization).
        let mut s2 = s.try_clone().unwrap();
        let reader = std::thread::spawn(move || crate::frame::read(&mut s2).unwrap().unwrap());
        crate::frame::write(&mut s, b"pong").unwrap();
        crate::frame::write(&mut c, b"late").unwrap();
        assert_eq!(reader.join().unwrap(), b"late");
        assert_eq!(crate::frame::read(&mut c).unwrap().unwrap(), b"pong");
        // Same process on both ends, so this cannot tell the two pid queries apart: see
        // `peer_is_the_other_process` for that.
        assert_eq!(s.peer().unwrap().pid, std::process::id());
        assert_eq!(c.peer().unwrap().pid, std::process::id());
        drop(c);
        assert!(crate::frame::read(&mut s).unwrap().is_none());
    }

    const CHILD_PIPE: &str = "BB_PASS_NM_TEST_PEER_PIPE";
    const CHILD_PARENT: &str = "BB_PASS_NM_TEST_PEER_PARENT";

    /// Two processes, so each end has a different pid: the client end (the native host's side) must
    /// report the server process and the server end the client process. With both ends in one
    /// process a `peer` that returns its own pid passes unnoticed.
    #[test]
    fn peer_is_the_other_process() {
        let name = unique_pipe() + "p";
        let l = Windows::listen(&name).unwrap();
        // The child is this test binary running only `peer_child`, which connects back to us.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ipc::windows::tests::peer_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_PIPE, &name)
            .env(CHILD_PARENT, std::process::id().to_string())
            .spawn()
            .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(l.accept());
        });
        let mut s = match rx.recv_timeout(std::time::Duration::from_secs(60)) {
            Ok(s) => s.unwrap(),
            Err(_) => {
                let _ = child.kill();
                panic!("the child never connected");
            }
        };
        // What the child (client end) saw as its peer: must be us, the server.
        let seen = crate::frame::read(&mut s).unwrap().unwrap();
        assert_eq!(
            String::from_utf8(seen).unwrap(),
            std::process::id().to_string(),
            "client end must report the server process"
        );
        // What we (server end) see: the child, with its image path.
        let peer = s.peer().unwrap();
        assert_ne!(peer.pid, std::process::id());
        assert_eq!(
            peer.pid,
            child.id(),
            "server end must report the client process"
        );
        assert_eq!(
            peer.exe.file_name(),
            std::env::current_exe().unwrap().file_name()
        );
        crate::frame::write(&mut s, b"ok").unwrap();
        assert!(child.wait().unwrap().success(), "child assertions failed");
    }

    /// Child half of `peer_is_the_other_process`; does nothing when run on its own.
    #[test]
    fn peer_child() {
        let Some(name) = std::env::var_os(CHILD_PIPE) else {
            return;
        };
        let parent: u32 = std::env::var(CHILD_PARENT).unwrap().parse().unwrap();
        let mut c = Windows::connect(name.to_str().unwrap()).unwrap();
        let peer = c.peer().unwrap();
        // Report before asserting, so the parent's message names the pid we got.
        crate::frame::write(&mut c, peer.pid.to_string().as_bytes()).unwrap();
        assert_ne!(peer.pid, std::process::id(), "peer() returned our own pid");
        assert_eq!(peer.pid, parent);
        assert_eq!(
            peer.exe.file_name(),
            std::env::current_exe().unwrap().file_name()
        );
        // Stay connected until the parent has looked us up.
        assert_eq!(crate::frame::read(&mut c).unwrap().unwrap(), b"ok");
    }

    #[test]
    fn check_host_refuses_another_path() {
        if std::env::var_os("BB_PASS_EXPECT_PEER").is_some() {
            return;
        }
        let name = unique_pipe() + "c";
        let l = Windows::listen(&name).unwrap();
        let t = std::thread::spawn(move || l.accept().unwrap());
        let _c = Windows::connect(&name).unwrap();
        let s = t.join().unwrap();
        let peer = s.peer().unwrap();
        // This test binary is not <some dir>\beebeeb-pass-nm.exe.
        let other = std::env::temp_dir();
        assert!(matches!(
            trust::check_host(&peer, &other),
            Trust::WrongPath(_)
        ));
        assert!(matches!(
            trust::check_app(&peer, &other),
            Trust::WrongPath(_)
        ));
    }

    #[test]
    fn dpapi_round_trip() {
        let sealed = Windows::protect(b"pair key").unwrap();
        assert_ne!(sealed, b"pair key");
        assert_eq!(Windows::unprotect(&sealed).unwrap(), b"pair key");
    }

    #[test]
    fn parent_chain_has_entries() {
        assert!(!parent_chain_names().is_empty());
    }
}

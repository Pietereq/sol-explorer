//! Single instance: the first Eksplorator process listens on a per-user channel
//! (Windows: named pipe `\\.\pipe\eksplorator-<user>`; elsewhere: a unix socket in the
//! temp dir). A later launch sends it its working directory and arguments and exits,
//! so Win+E and double-clicked folders open as new tabs instead of new processes.
//!
//! Protocol: one message per connection, the client writes it and closes.
//! `EK1\n` + cwd + (`\0` + arg)*, UTF-8, at most [`MAX_MESSAGE`] bytes.
/// Largest accepted message (longer ones are cut and rejected).
pub const MAX_MESSAGE: usize = 64 * 1024;
const MAGIC: &[u8] = b"EK1\n";

/// What a second launch asks the running instance to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// Working directory of the launching process (relative arguments are resolved against it).
    pub cwd: String,
    /// Command-line arguments without the program name.
    pub args: Vec<String>,
}

impl Request {
    /// The request of the current process (lossy for non-Unicode arguments).
    pub fn from_env() -> Self {
        Request {
            cwd: std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            args: std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect(),
        }
    }
}

/// Wire form of `r`. NUL characters inside fields are dropped (they cannot occur in paths).
pub fn encode(r: &Request) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend(r.cwd.replace('\0', "").as_bytes());
    for a in &r.args {
        out.push(0);
        out.extend(a.replace('\0', "").as_bytes());
    }
    out
}

/// Parses a message from [`encode`]; None for anything else.
pub fn decode(bytes: &[u8]) -> Option<Request> {
    if bytes.len() > MAX_MESSAGE {
        return None;
    }
    let body = std::str::from_utf8(bytes.strip_prefix(MAGIC)?).ok()?;
    let mut parts = body.split('\0');
    let cwd = parts.next()?.to_string();
    Some(Request { cwd, args: parts.map(String::from).collect() })
}

/// Channel name for `user`: `eksplorator-<user>` with only `[A-Za-z0-9_-]` kept.
pub fn channel_name_for(user: &str) -> String {
    let clean: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    if clean.is_empty() { "eksplorator".into() } else { format!("eksplorator-{}", clean.to_lowercase()) }
}

/// Channel name for the current user (`USERNAME` / `USER`).
pub fn channel_name() -> String {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    channel_name_for(&user)
}

/// Result of [`claim`].
pub enum Claim {
    /// We are the first instance; start the listener with [`Listener::spawn`].
    Primary(Listener),
    /// Another instance got the request; this process should exit.
    Forwarded,
    /// Neither worked (reason); run as a separate instance.
    Standalone(String),
}

/// Sends `req` to a running instance on channel `name`, or becomes the instance.
pub fn claim(name: &str, req: &Request) -> Claim {
    imp::claim(name, &encode(req))
}

/// The first instance's end of the channel.
pub struct Listener(imp::Server);

impl Listener {
    /// Accepts requests on a background thread for the life of the process and calls
    /// `on_request` (on that thread) for each valid one.
    pub fn spawn(self, on_request: impl FnMut(Request) + Send + 'static) {
        let server = self.0;
        let _ = std::thread::Builder::new().name("ek-instance".into()).spawn(move || server.run(on_request));
    }
}

/// Reads one message (bounded) from a connection.
fn read_message(r: impl std::io::Read) -> Option<Request> {
    use std::io::Read;
    let mut buf = Vec::new();
    r.take(MAX_MESSAGE as u64 + 1).read_to_end(&mut buf).ok()?;
    decode(&buf)
}

#[cfg(unix)]
mod imp {
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    pub struct Server(UnixListener);

    fn socket_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{name}.sock"))
    }

    fn send(path: &std::path::Path, msg: &[u8]) -> bool {
        match UnixStream::connect(path) {
            Ok(mut s) => s.write_all(msg).is_ok(),
            Err(_) => false,
        }
    }

    pub fn claim(name: &str, msg: &[u8]) -> super::Claim {
        let path = socket_path(name);
        if send(&path, msg) {
            return super::Claim::Forwarded;
        }
        // Nobody listens: a leftover socket file from a crashed instance.
        let _ = std::fs::remove_file(&path);
        match UnixListener::bind(&path) {
            Ok(l) => super::Claim::Primary(super::Listener(Server(l))),
            Err(e) => {
                if send(&path, msg) {
                    super::Claim::Forwarded
                } else {
                    super::Claim::Standalone(e.to_string())
                }
            }
        }
    }

    impl Server {
        pub fn run(self, mut on_request: impl FnMut(super::Request)) {
            for conn in self.0.incoming() {
                match conn {
                    Ok(s) => {
                        if let Some(r) = super::read_message(s) {
                            on_request(r);
                        }
                    }
                    Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
                }
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::io::Write;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::time::Duration;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeServerProcessId, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    /// Pipe path and the instance waiting for the next client (raw handle value).
    pub struct Server {
        path: Vec<u16>,
        handle: isize,
    }

    fn pipe_path(name: &str) -> String {
        format!(r"\\.\pipe\{name}")
    }

    fn create(path: &[u16], first: bool) -> Option<HANDLE> {
        let mut mode = PIPE_ACCESS_INBOUND;
        if first {
            mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(path.as_ptr()),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                0,
                super::MAX_MESSAGE as u32,
                0,
                None,
            )
        };
        (!h.is_invalid()).then_some(h)
    }

    enum Sent {
        Yes,
        NoServer,
    }

    fn send(path: &str, wide: &[u16], msg: &[u8]) -> Sent {
        for _ in 0..5 {
            match std::fs::OpenOptions::new().write(true).open(path) {
                Ok(mut f) => {
                    // Let the running instance take the foreground (we got it from the user's click).
                    let mut pid = 0u32;
                    if unsafe { GetNamedPipeServerProcessId(HANDLE(f.as_raw_handle()), &mut pid) }.is_ok() && pid != 0 {
                        let _ = unsafe { AllowSetForegroundWindow(pid) };
                    }
                    return if f.write_all(msg).is_ok() { Sent::Yes } else { Sent::NoServer };
                }
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                    let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 500) };
                }
                Err(_) => return Sent::NoServer,
            }
        }
        Sent::NoServer
    }

    pub fn claim(name: &str, msg: &[u8]) -> super::Claim {
        let path = pipe_path(name);
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        for attempt in 0..3 {
            if let Sent::Yes = send(&path, &wide, msg) {
                return super::Claim::Forwarded;
            }
            if let Some(h) = create(&wide, true) {
                return super::Claim::Primary(super::Listener(Server { path: wide, handle: h.0 as isize }));
            }
            let err = unsafe { GetLastError() };
            if err != ERROR_ACCESS_DENIED {
                return super::Claim::Standalone(ek_core::trf!("CreateNamedPipeW: błąd {}", "CreateNamedPipeW: error {}", err.0));
            }
            // Another process just became the instance: give it a moment, then send again.
            std::thread::sleep(Duration::from_millis(50 * (attempt + 1)));
        }
        super::Claim::Standalone(ek_core::tr("nie udało się połączyć z działającym Eksploratorem", "could not connect to the running Sol Explorer").into())
    }

    impl Server {
        pub fn run(self, mut on_request: impl FnMut(super::Request)) {
            let mut cur = HANDLE(self.handle as *mut core::ffi::c_void);
            loop {
                let connected = match unsafe { ConnectNamedPipe(cur, None) } {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                };
                // Keep one instance listening at all times, so a client never sees
                // "no pipe" and starts a second primary.
                let next = create(&self.path, false);
                if connected {
                    // The File owns the handle and closes it after reading.
                    let f = unsafe { std::fs::File::from_raw_handle(cur.0) };
                    if let Some(r) = super::read_message(f) {
                        on_request(r);
                    }
                } else {
                    let _ = unsafe { CloseHandle(cur) };
                    std::thread::sleep(Duration::from_millis(100));
                }
                cur = match next.or_else(|| {
                    std::thread::sleep(Duration::from_secs(1));
                    create(&self.path, false)
                }) {
                    Some(h) => h,
                    None => return,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let r = Request { cwd: r"C:\Users\a".into(), args: vec![r"D:\Gry".into(), "".into(), "zażółć gęślą".into()] };
        assert_eq!(decode(&encode(&r)), Some(r));
        let empty = Request::default();
        assert_eq!(decode(&encode(&empty)), Some(empty));
    }

    #[test]
    fn nul_inside_fields_is_dropped() {
        let r = Request { cwd: "a\0b".into(), args: vec!["c\0d".into()] };
        assert_eq!(decode(&encode(&r)), Some(Request { cwd: "ab".into(), args: vec!["cd".into()] }));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(decode(b""), None);
        assert_eq!(decode(b"GET / HTTP/1.1\r\n"), None);
        assert_eq!(decode(b"EK1\n\xff\xfe"), None);
        let mut big = MAGIC.to_vec();
        big.resize(MAX_MESSAGE + 1, b'a');
        assert_eq!(decode(&big), None);
    }

    #[test]
    fn channel_names() {
        assert_eq!(channel_name_for("Szef Kowalski"), "eksplorator-szefkowalski");
        assert_eq!(channel_name_for(r"..\..\x"), "eksplorator-x");
        assert_eq!(channel_name_for(""), "eksplorator");
        assert!(channel_name().starts_with("eksplorator"));
    }

    #[test]
    #[cfg(unix)]
    fn second_launch_is_forwarded() {
        let name = format!("ek-test-{}", std::process::id());
        let first = Request { cwd: "/".into(), args: vec![] };
        let Claim::Primary(listener) = claim(&name, &first) else { panic!("expected primary") };
        let (tx, rx) = std::sync::mpsc::channel();
        listener.spawn(move |r| {
            let _ = tx.send(r);
        });
        let second = Request { cwd: "/tmp".into(), args: vec!["/home".into()] };
        assert!(matches!(claim(&name, &second), Claim::Forwarded));
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)).ok(), Some(second));
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("{name}.sock")));
    }
}

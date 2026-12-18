use eframe::egui;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
const MAX: u64 = 16 * 1024 * 1024;
#[cfg(unix)]
use std::os::fd::AsRawFd as InputHandle;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle as InputHandle;

#[cfg(windows)]
fn ready(input: &impl InputHandle) -> std::io::Result<bool> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileType(handle: *mut c_void) -> u32;
        fn PeekNamedPipe(
            handle: *mut c_void,
            data: *mut c_void,
            len: u32,
            read: *mut u32,
            available: *mut u32,
            remaining: *mut u32,
        ) -> i32;
    }
    let h = input.as_raw_handle();
    let mut available = 0;
    // The editor owns the only writer. Never enter a blocking read on an empty pipe.
    unsafe {
        match GetFileType(h) {
            1 => return Ok(true), // redirected regular file
            3 => (),
            _ => {
                return Err(std::io::Error::other(
                    "Expected an editor pipe or redirected file",
                ));
            }
        }
        if PeekNamedPipe(
            h,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut available,
            std::ptr::null_mut(),
        ) == 0
        {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::BrokenPipe {
                return Ok(true);
            } // read reports EOF
            return Err(e);
        }
    }
    Ok(available != 0)
}
#[cfg(unix)]
fn ready(input: &impl InputHandle) -> std::io::Result<bool> {
    let mut fd = libc::pollfd {
        fd: input.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    match unsafe { libc::poll(&mut fd, 1, 0) } {
        -1 => Err(std::io::Error::last_os_error()),
        n => Ok(n > 0),
    }
}
pub fn read(
    mut input: impl Read + InputHandle,
    stop: &AtomicBool,
    limit: Duration,
) -> Result<String, String> {
    let mut bytes = Vec::new();
    let mut block = vec![0; 65536];
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) {
            return Err("Import cancelled".into());
        }
        if start.elapsed() >= limit {
            return Err("IDE timed out. Close the input pipe after sending the buffer.".into());
        }
        if !ready(&input).map_err(|e| e.to_string())? {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        match input.read(&mut block) {
            Ok(0) => break,
            Ok(n) if bytes.len() + n > MAX as usize => return Err("Buffer exceeds 16 MiB".into()),
            Ok(n) => bytes.extend_from_slice(&block[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => break,
            Err(e) => return Err(e.to_string()),
        }
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub path: String,
    pub data: Option<String>,
}
impl Snapshot {
    // This opaque tag is only a live remapping key. Never feed it to the parser,
    // use it for authentication or incorporate it into saved scene geometry.
    fn tagged(&self) -> Option<(&str, &str)> {
        let (id, name) = self.path.strip_prefix("ct-doc-")?.split_once('/')?;
        (id.len() == 32
            && id.bytes().all(|c| c.is_ascii_hexdigit())
            && !name.is_empty()
            && !name.contains(['/', '\\']))
        .then_some((name, id))
    }

    fn identify(&mut self) -> Result<(), String> {
        if self.data.is_some() && self.tagged().is_none() {
            // Older integrations only send a basename. Never assume that
            // consecutive buffers called "buffer.rs" are the same document.
            let mut id = [0; 16];
            getrandom::fill(&mut id).map_err(|e| e.to_string())?;
            let name = self
                .path
                .rsplit(['/', '\\'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("buffer");
            self.path = format!("ct-doc-{:032x}/{name}", u128::from_ne_bytes(id));
        }
        Ok(())
    }

    pub fn document(&self) -> (&str, &str) {
        self.tagged().expect("receiver identifies buffer snapshots")
    }
}
pub struct Receiver {
    pub token: String,
    port: u16,
    stop: Arc<AtomicBool>,
    last: Arc<Mutex<Option<Snapshot>>>,
}
impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, self.port).into(),
            Duration::from_millis(80),
        );
    }
}
impl Receiver {
    pub fn take(&self) -> Option<Snapshot> {
        self.last.lock().ok()?.take()
    }
    pub fn enable(ctx: egui::Context) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let mut secret = [0u8; 16];
        getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
        let key = format!("{:032x}", u128::from_ne_bytes(secret));
        let rx = Self {
            port,
            token: format!("{port}-{key}"),
            stop: Arc::default(),
            last: Arc::default(),
        };
        let last = rx.last.clone();
        let stop = rx.stop.clone();
        std::thread::spawn(move || {
            for incoming in listener.incoming() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = incoming else { break };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0; 32];
                if stream.read_exact(&mut buf).is_err() || buf != key.as_bytes() {
                    continue;
                }
                if stream.write_all(b"CT03").is_err() {
                    continue;
                }
                let mut bytes = vec![];
                if let Ok(n) = (&mut stream).take(MAX * 6 + 65536).read_to_end(&mut bytes)
                    && n > 0
                    && let Ok(mut item) = serde_json::from_slice::<Snapshot>(&bytes)
                    && item.data.as_ref().is_none_or(|v| v.len() <= MAX as usize)
                    && item.identify().is_ok()
                    && !stop.load(Ordering::Acquire)
                {
                    *last.lock().unwrap() = Some(item);
                    let _ = stream.write_all(&[1]);
                    ctx.request_repaint();
                }
            }
        });
        Ok(rx)
    }
}
pub fn send(token: &str, item: &Snapshot) -> Result<(), String> {
    let (port, key) = token.split_once('-').ok_or("Paste a window code.")?;
    let port = port.parse::<u16>().map_err(|_| "Bad window code")?;
    let mut stream =
        TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(2))
            .map_err(|_| "CodeThread window unavailable")?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
    stream
        .write_all(key.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut response = [0; 4];
    stream
        .read_exact(&mut response)
        .map_err(|_| "Window did not accept the code")?;
    if &response != b"CT03" {
        return Err("Invalid window".into());
    }
    let data = serde_json::to_vec(item).map_err(|e| e.to_string())?;
    stream.write_all(&data).map_err(|e| e.to_string())?;
    let _ = stream.shutdown(Shutdown::Write);
    let mut ack = [0];
    stream
        .read_exact(&mut ack)
        .map_err(|_| "Refresh not accepted")?;
    if ack != [1] {
        return Err("Window disconnected".into());
    }
    Ok(())
}
#[test]
fn selected_window() {
    let a = Receiver::enable(egui::Context::default()).unwrap();
    let b = Receiver::enable(egui::Context::default()).unwrap();
    send(
        &a.token,
        &Snapshot {
            data: Some("fn hello() {}".into()),
            path: "demo.rs".into(),
        },
    )
    .unwrap();
    assert!(b.take().is_none());
    assert_eq!(a.take().unwrap().document().0, "demo.rs");
}

#[test]
fn document_ids_are_stable_only_for_tagged_buffers() {
    let mut a = Snapshot {
        path: "buffer.rs".into(),
        data: Some(String::new()),
    };
    let mut b = Snapshot {
        path: a.path.clone(),
        data: a.data.clone(),
    };
    a.identify().unwrap();
    b.identify().unwrap();
    assert_ne!(a.document().1, b.document().1);
    b.path = a.path.clone();
    b.identify().unwrap();
    assert_eq!(a.document(), b.document());
    let mut project = Snapshot {
        path: "project".into(),
        data: None,
    };
    project.identify().unwrap();
    assert_eq!(project.path, "project");
}
#[test]
fn reader_stops() {
    for data in [b"".as_slice(), b"hello"] {
        let (rx, mut tx) = std::io::pipe().unwrap();
        tx.write_all(data).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let t = std::thread::spawn(move || read(rx, &c, Duration::from_secs(1)));
        std::thread::sleep(Duration::from_millis(50));
        cancel.store(true, Ordering::Release);
        assert_eq!(t.join().unwrap().unwrap_err(), "Import cancelled");
        assert!(tx.write_all(b"reader closed").is_err());
    }
    let (rx, _tx) = std::io::pipe().unwrap();
    assert!(
        read(rx, &AtomicBool::new(false), Duration::from_millis(80))
            .unwrap_err()
            .contains("timed out")
    );
}

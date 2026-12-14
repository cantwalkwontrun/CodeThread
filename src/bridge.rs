use eframe::egui;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
const MAX: u64 = 16 * 1024 * 1024;
pub fn read(
    input: impl Read + Send + 'static,
    stop: &AtomicBool,
    limit: Duration,
) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        let result = input
            .take(MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())
            .and_then(|n| {
                if n as u64 > MAX {
                    Err("Buffer exceeds 16 MiB".into())
                } else {
                    String::from_utf8(bytes).map_err(|e| e.to_string())
                }
            });
        let _ = tx.send(result);
    });
    let start = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) {
            return Err("Import cancelled".into());
        }
        if start.elapsed() >= limit {
            return Err("IDE timed out. Close the input pipe after sending the buffer.".into());
        }
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok(v) => return v,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Reader stopped".into()),
            _ => {}
        }
    }
}
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub path: String,
    pub data: Option<String>,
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
                    && let Ok(item) = serde_json::from_slice::<Snapshot>(&bytes)
                    && item.data.as_ref().is_none_or(|v| v.len() <= MAX as usize)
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
    assert_eq!(a.take().unwrap().path, "demo.rs");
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
        drop(tx);
    }
    let (rx, _tx) = std::io::pipe().unwrap();
    assert!(
        read(rx, &AtomicBool::new(false), Duration::from_millis(80))
            .unwrap_err()
            .contains("timed out")
    );
}

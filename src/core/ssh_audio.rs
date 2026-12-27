//! Built-in SSH Audio Bridge for remote terminal playback over SSH.
//!
//! When `stube --ssh-audio [PORT]` (or `STREAMTUBE_SSH_AUDIO=<port>`) is enabled on a
//! remote Linux/Unix server:
//! 1. Creates a private POSIX FIFO (`mkfifo`) and configures `libmpv` with `ao=pcm`
//!    (`48 kHz`, `s16le`, stereo, `ao-pcm-waveheader=no`).
//! 2. Continuously drains the FIFO in a background thread (so `libmpv` never blocks even
//!    when no listener is connected) and fans out PCM chunks to connected HTTP clients.
//! 3. Serves a loopback-only HTTP server on `127.0.0.1:<port>`:
//!    - `GET /`           — Minimal dark HTML5 `<audio>` player page (works in any browser).
//!    - `GET /stream.wav` — Infinite streaming WAV (`RIFF` + live 48 kHz s16le PCM) for
//!      `stube audio-recv` or browsers after `ssh -L <port>:127.0.0.1:<port> user@host`.
//!    - `GET /status`     — JSON health/client count payload.
use anyhow::{Context, Result, anyhow};
use crossbeam_channel::{Sender, bounded};
use parking_lot::Mutex;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// Default loopback TCP port for the SSH Audio Bridge.
pub const DEFAULT_PORT: u16 = 9876;
/// Standard PCM sample rate (Hz) emitted by `libmpv`'s `ao=pcm`.
pub const SAMPLE_RATE: u32 = 48_000;
/// Stereo channels.
pub const CHANNELS: u16 = 2;
/// 16-bit signed little-endian samples.
pub const BITS_PER_SAMPLE: u16 = 16;

struct BridgeState {
    port: u16,
    fifo_path: Option<PathBuf>,
    stop: Arc<AtomicBool>,
    clients: Arc<Mutex<Vec<Sender<Arc<[u8]>>>>>,
    client_count: Arc<AtomicUsize>,
}

static BRIDGE: OnceLock<Mutex<Option<BridgeState>>> = OnceLock::new();

fn bridge_slot() -> &'static Mutex<Option<BridgeState>> {
    BRIDGE.get_or_init(|| Mutex::new(None))
}

/// Returns `true` if the SSH Audio Bridge is currently active.
pub fn is_active() -> bool {
    bridge_slot().lock().is_some()
}

/// Returns the active loopback TCP port if the SSH Audio Bridge is running.
pub fn active_port() -> Option<u16> {
    bridge_slot().lock().as_ref().map(|b| b.port)
}

/// Returns `libmpv` audio output options routing audio into the SSH Audio Bridge FIFO.
/// Returns an empty vector if the bridge is not active or no FIFO is available.
pub fn mpv_ao_options() -> Vec<(String, String)> {
    let guard = bridge_slot().lock();
    let Some(state) = guard.as_ref() else {
        return Vec::new();
    };
    let Some(fifo) = &state.fifo_path else {
        return Vec::new();
    };
    vec![
        ("ao".into(), "pcm".into()),
        ("ao-pcm-file".into(), fifo.to_string_lossy().into_owned()),
        ("ao-pcm-waveheader".into(), "no".into()),
        ("audio-channels".into(), "stereo".into()),
        ("audio-samplerate".into(), SAMPLE_RATE.to_string()),
        ("audio-format".into(), "s16".into()),
    ]
}

/// Starts the singleton SSH Audio Bridge on `127.0.0.1:<port>`.
/// Safe to call repeatedly; if already running, returns the bound port.
pub fn start(port: u16) -> Result<u16> {
    let mut slot = bridge_slot().lock();
    if let Some(existing) = slot.as_ref() {
        return Ok(existing.port);
    }

    let listener = TcpListener::bind(("127.0.0.1", port))
        .with_context(|| format!("bind SSH Audio Bridge on 127.0.0.1:{port}"))?;
    let bound_port = listener.local_addr()?.port();

    let stop = Arc::new(AtomicBool::new(false));
    let clients: Arc<Mutex<Vec<Sender<Arc<[u8]>>>>> = Arc::new(Mutex::new(Vec::new()));
    let client_count = Arc::new(AtomicUsize::new(0));

    let fifo_path = setup_fifo_reader(Arc::clone(&stop), Arc::clone(&clients))?;

    spawn_http_acceptor(
        listener,
        bound_port,
        Arc::clone(&stop),
        Arc::clone(&clients),
        Arc::clone(&client_count),
    )?;

    *slot = Some(BridgeState {
        port: bound_port,
        fifo_path,
        stop,
        clients,
        client_count,
    });
    Ok(bound_port)
}

/// Stops the SSH Audio Bridge and removes any temporary FIFO file.
pub fn shutdown() {
    let state = bridge_slot().lock().take();
    if let Some(st) = state {
        st.stop.store(true, Ordering::Relaxed);
        st.clients.lock().clear();
        // Wake the blocking TCP accept loop cleanly.
        let _ = TcpStream::connect(("127.0.0.1", st.port));
        if let Some(fifo) = st.fifo_path {
            let _ = std::fs::remove_file(fifo);
        }
    }
}

/// Builds a standard 44-byte streaming WAV header (`RIFF` / `WAVE` / `fmt ` / `data`)
/// with unknown/maximum length (`0x7FFF_FFFF`) so browsers and `libmpv` play continuously.
pub fn streaming_wav_header(sample_rate: u32, channels: u16, bits_per_sample: u16) -> [u8; 44] {
    let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32 / 8);
    let block_align = channels * (bits_per_sample / 8);
    let stream_len: u32 = 0x7FFF_FFFF;
    let riff_len: u32 = stream_len.saturating_sub(8);

    let mut hdr = [0u8; 44];
    hdr[0..4].copy_from_slice(b"RIFF");
    hdr[4..8].copy_from_slice(&riff_len.to_le_bytes());
    hdr[8..12].copy_from_slice(b"WAVE");
    hdr[12..16].copy_from_slice(b"fmt ");
    hdr[16..20].copy_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    hdr[20..22].copy_from_slice(&1u16.to_le_bytes()); // AudioFormat = 1 (PCM)
    hdr[22..24].copy_from_slice(&channels.to_le_bytes());
    hdr[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    hdr[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    hdr[32..34].copy_from_slice(&block_align.to_le_bytes());
    hdr[34..36].copy_from_slice(&bits_per_sample.to_le_bytes());
    hdr[36..40].copy_from_slice(b"data");
    hdr[40..44].copy_from_slice(&stream_len.to_le_bytes());
    hdr
}

fn broadcast_chunk(clients: &Mutex<Vec<Sender<Arc<[u8]>>>>, chunk: Arc<[u8]>) {
    let mut guard = clients.lock();
    if guard.is_empty() {
        return;
    }
    guard.retain(|tx| match tx.try_send(Arc::clone(&chunk)) {
        Ok(()) => true,
        // Drop stale frames for slow listeners instead of stalling libmpv;
        // only disconnect when the receiver was closed.
        Err(crossbeam_channel::TrySendError::Full(_)) => true,
        Err(crossbeam_channel::TrySendError::Disconnected(_)) => false,
    });
}

#[cfg(unix)]
fn setup_fifo_reader(
    stop: Arc<AtomicBool>,
    clients: Arc<Mutex<Vec<Sender<Arc<[u8]>>>>>,
) -> Result<Option<PathBuf>> {
    use std::fs::OpenOptions;
    use std::io::Read;

    let fifo_path = std::env::temp_dir().join(format!("stube-ssh-audio-{}.pcm", std::process::id()));
    let _ = std::fs::remove_file(&fifo_path);

    let status = std::process::Command::new("mkfifo")
        .arg("-m")
        .arg("600")
        .arg(&fifo_path)
        .status()
        .context("failed to run `mkfifo` for SSH Audio Bridge")?;
    if !status.success() {
        return Err(anyhow!("`mkfifo` exited with status {status}"));
    }

    // Opening a POSIX FIFO with `O_RDWR` prevents `open()` from blocking before `libmpv`
    // connects and prevents premature EOF when `libmpv` closes/reopens between videos.
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&fifo_path)
        .with_context(|| format!("open FIFO {}", fifo_path.display()))?;

    std::thread::Builder::new()
        .name("ssh-audio-fifo".into())
        .spawn(move || {
            // ~20ms of 48kHz stereo s16le PCM = 3840 bytes (keeps end-to-end latency very low).
            let mut buf = [0u8; 3840];
            while !stop.load(Ordering::Relaxed) {
                match file.read(&mut buf) {
                    Ok(0) => std::thread::sleep(std::time::Duration::from_millis(5)),
                    Ok(n) => {
                        let chunk: Arc<[u8]> = Arc::from(&buf[..n]);
                        broadcast_chunk(&clients, chunk);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        })
        .context("spawn ssh-audio-fifo thread")?;

    Ok(Some(fifo_path))
}

#[cfg(not(unix))]
fn setup_fifo_reader(
    _stop: Arc<AtomicBool>,
    _clients: Arc<Mutex<Vec<Sender<Arc<[u8]>>>>>,
) -> Result<Option<PathBuf>> {
    // Windows clients primarily use `stube audio-recv` to connect to a Linux SSH server.
    // The HTTP bridge still starts cleanly for diagnostics/testing without a POSIX FIFO.
    Ok(None)
}

fn spawn_http_acceptor(
    listener: TcpListener,
    port: u16,
    stop: Arc<AtomicBool>,
    clients: Arc<Mutex<Vec<Sender<Arc<[u8]>>>>>,
    client_count: Arc<AtomicUsize>,
) -> Result<()> {
    std::thread::Builder::new()
        .name("ssh-audio-http".into())
        .spawn(move || {
            for incoming in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = incoming else {
                    continue;
                };
                let clients_c = Arc::clone(&clients);
                let count_c = Arc::clone(&client_count);
                let stop_c = Arc::clone(&stop);
                let _ = std::thread::Builder::new()
                    .name("ssh-audio-client".into())
                    .spawn(move || {
                        let _ = handle_http_client(stream, port, stop_c, clients_c, count_c);
                    });
            }
        })
        .context("spawn ssh-audio-http thread")?;
    Ok(())
}

fn handle_http_client(
    mut stream: TcpStream,
    port: u16,
    stop: Arc<AtomicBool>,
    clients: Arc<Mutex<Vec<Sender<Arc<[u8]>>>>>,
    client_count: Arc<AtomicUsize>,
) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut req_line = String::new();
    if reader.read_line(&mut req_line)? == 0 {
        return Ok(());
    }
    // Drain request headers.
    let mut hdr = String::new();
    while reader.read_line(&mut hdr)? > 0 {
        if hdr == "\r\n" || hdr == "\n" {
            break;
        }
        hdr.clear();
    }

    let path = req_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");

    match path {
        "/status" => {
            let body = format!(
                r#"{{"ok":true,"port":{port},"sample_rate":{SAMPLE_RATE},"channels":{CHANNELS},"bits_per_sample":{BITS_PER_SAMPLE},"clients":{}}}"#,
                client_count.load(Ordering::Relaxed)
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes())?;
            stream.flush()?;
        }
        "/stream.wav" => {
            let _ = stream.set_read_timeout(None);
            let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(10)));
            let resp = "HTTP/1.1 200 OK\r\n\
                Content-Type: audio/wav\r\n\
                Cache-Control: no-store, no-cache\r\n\
                Pragma: no-cache\r\n\
                Connection: close\r\n\r\n";
            stream.write_all(resp.as_bytes())?;
            let wav_hdr = streaming_wav_header(SAMPLE_RATE, CHANNELS, BITS_PER_SAMPLE);
            stream.write_all(&wav_hdr)?;
            stream.flush()?;

            // Bounded queue (~640ms max buffer at 20ms/chunk) keeps latency tight.
            let (tx, rx) = bounded::<Arc<[u8]>>(32);
            clients.lock().push(tx);
            client_count.fetch_add(1, Ordering::Relaxed);

            while !stop.load(Ordering::Relaxed) {
                match rx.recv_timeout(std::time::Duration::from_millis(500)) {
                    Ok(chunk) => {
                        if stream.write_all(&chunk).is_err() {
                            break;
                        }
                    }
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                }
            }
            client_count.fetch_sub(1, Ordering::Relaxed);
        }
        _ => {
            let body = format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
                <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
                <title>StreamTube-CLI — SSH Audio Bridge</title>\
                <style>body{{font-family:system-ui,sans-serif;background:#1e1e2e;color:#cdd6f4;\
                display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0;}}\
                .card{{background:#313244;padding:2rem;border-radius:14px;max-width:460px;width:92%;\
                box-shadow:0 12px 32px rgba(0,0,0,.4);}}h1{{margin:0 0 .5rem;font-size:1.25rem;}}\
                p{{color:#a6adc8;font-size:.9rem;line-height:1.5;}}code{{background:#181825;\
                padding:.2rem .45rem;border-radius:6px;color:#89b4fa;}}audio{{width:100%;margin-top:1rem;}}\
                </style></head><body><div class=\"card\"><h1>StreamTube-CLI SSH Audio</h1>\
                <p>Live 48 kHz stereo PCM stream from your remote <code>stube --ssh-audio</code> session\
                (port <code>{port}</code>). Click Play below, or run <code>stube audio-recv</code> locally\
                for lowest latency.</p><audio controls autoplay src=\"/stream.wav\"></audio></div></body></html>"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes())?;
            stream.flush()?;
        }
    }
    Ok(())
}

/// Returns the formatted loopback stream URL for a given port.
pub fn stream_url_for_port(port: u16) -> String {
    format!("http://127.0.0.1:{port}/stream.wav")
}

/// Helper used by tests to spin up an isolated HTTP bridge instance on an ephemeral port.
#[cfg(test)]
fn start_isolated_for_test() -> (SocketAddr, Arc<AtomicBool>, Arc<Mutex<Vec<Sender<Arc<[u8]>>>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let clients = Arc::new(Mutex::new(Vec::new()));
    let count = Arc::new(AtomicUsize::new(0));
    spawn_http_acceptor(listener, addr.port(), Arc::clone(&stop), Arc::clone(&clients), count).unwrap();
    (addr, stop, clients)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn builds_valid_streaming_wav_header() {
        let hdr = streaming_wav_header(48_000, 2, 16);
        assert_eq!(&hdr[0..4], b"RIFF");
        assert_eq!(&hdr[8..12], b"WAVE");
        assert_eq!(&hdr[12..16], b"fmt ");
        assert_eq!(u16::from_le_bytes([hdr[20], hdr[21]]), 1); // PCM
        assert_eq!(u16::from_le_bytes([hdr[22], hdr[23]]), 2); // Stereo
        assert_eq!(u32::from_le_bytes([hdr[24], hdr[25], hdr[26], hdr[27]]), 48_000);
        assert_eq!(u32::from_le_bytes([hdr[28], hdr[29], hdr[30], hdr[31]]), 192_000);
        assert_eq!(u16::from_le_bytes([hdr[32], hdr[33]]), 4); // Block align
        assert_eq!(u16::from_le_bytes([hdr[34], hdr[35]]), 16); // Bits per sample
        assert_eq!(&hdr[36..40], b"data");
    }

    #[test]
    fn http_server_serves_status_html_and_live_pcm_stream() {
        let (addr, stop, clients) = start_isolated_for_test();

        // 1. Check /status JSON endpoint
        let mut s1 = TcpStream::connect(addr).unwrap();
        s1.write_all(b"GET /status HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut out = String::new();
        s1.read_to_string(&mut out).unwrap();
        assert!(out.contains("200 OK"));
        assert!(out.contains("\"sample_rate\":48000"));

        // 2. Check / HTML5 player endpoint
        let mut s2 = TcpStream::connect(addr).unwrap();
        s2.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        let mut html = String::new();
        s2.read_to_string(&mut html).unwrap();
        assert!(html.contains("<audio controls autoplay src=\"/stream.wav\">"));

        // 3. Check /stream.wav header + live PCM broadcast payload
        let mut s3 = TcpStream::connect(addr).unwrap();
        s3.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
        s3.write_all(b"GET /stream.wav HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();

        // Read HTTP headers + 44-byte WAV header
        let mut raw = vec![0u8; 512];
        let mut total = 0usize;
        let header_end;
        loop {
            let n = s3.read(&mut raw[total..]).unwrap();
            assert!(n > 0);
            total += n;
            if let Some(pos) = raw[..total].windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        // Ensure we have the full 44-byte WAV header
        while total < header_end + 44 {
            let n = s3.read(&mut raw[total..]).unwrap();
            assert!(n > 0);
            total += n;
        }
        assert_eq!(&raw[header_end..header_end + 4], b"RIFF");
        assert_eq!(&raw[header_end + 8..header_end + 12], b"WAVE");

        // Wait briefly for client registration then broadcast a known PCM payload
        for _ in 0..20 {
            if !clients.lock().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let payload = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        broadcast_chunk(&clients, Arc::from(&payload[..]));

        while total < header_end + 44 + payload.len() {
            let n = s3.read(&mut raw[total..]).unwrap();
            assert!(n > 0);
            total += n;
        }
        assert_eq!(&raw[header_end + 44..header_end + 44 + payload.len()], &payload);

        stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(addr);
    }
}


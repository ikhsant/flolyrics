//! macOS.
//!
//! Sumber utama: **Now Playing sistem** lewat [`mediaremote-adapter`](https://github.com/ungive/mediaremote-adapter)
//! (BSD-3-Clause). Sejak macOS 15.4, app pihak ketiga tidak boleh memanggil
//! framework privat MediaRemote secara langsung, tetapi `/usr/bin/perl` (milik Apple)
//! masih boleh. Adapter memuat framework kecil ke dalam perl dan men-stream JSON.
//! Ini membaca semua sumber: YouTube di Chrome/Safari/Arc/Edge, Spotify, Music, dll.
//!
//! Cadangan: AppleScript ke Spotify / Music jika adapter tidak tersedia/gagal.

use super::nowplaying::NowPlayingState;
use super::parse::parse_tab_line;
use super::{MediaProvider, MediaSnapshot};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SCRIPT: &str = r#"
on fmt(st, t, a, al, d, p, src)
    set tb to (ASCII character 9)
    return st & tb & t & tb & a & tb & al & tb & d & tb & p & tb & src
end fmt

if application "Spotify" is running then
    tell application "Spotify"
        set st to player state as text
        if st is "playing" or st is "paused" then
            set t to current track
            return my fmt(st, name of t, artist of t, album of t, (duration of t) as integer, ((player position) * 1000) as integer, "Spotify")
        end if
    end tell
end if
if application "Music" is running then
    tell application "Music"
        set st to player state as text
        if st is "playing" or st is "paused" then
            set t to current track
            return my fmt(st, name of t, artist of t, album of t, ((duration of t) * 1000) as integer, ((player position) * 1000) as integer, "Music")
        end if
    end tell
end if
return "none"
"#;

/// Cadangan AppleScript (Spotify & Music saja).
pub struct AppleScriptProvider;

impl AppleScriptProvider {
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String> {
        let out = Command::new("osascript")
            .args(["-e", SCRIPT])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if err.contains("-1743") {
                return Err("Izin Automation ditolak. Buka System Settings → Privacy & Security → Automation, \
                            lalu izinkan Floating Lyric mengontrol Spotify/Music."
                    .into());
            }
            return Err(format!("AppleScript: {err}"));
        }
        Ok(parse_tab_line(&String::from_utf8_lossy(&out.stdout)))
    }
}

/// Lokasi file adapter di dalam bundle `.app`.
fn adapter_paths() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    // .../Floating Lyric.app/Contents/MacOS/floating-lyric
    let contents = exe.parent()?.parent()?;
    let script = contents.join("Resources").join("mediaremote-adapter.pl");
    let framework = contents
        .join("Frameworks")
        .join("MediaRemoteAdapter.framework");
    (script.exists() && framework.exists()).then_some((script, framework))
}

fn now_epoch_micros() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as i64)
        .unwrap_or(0)
}

struct Adapter {
    child: Child,
    state: Arc<Mutex<NowPlayingState>>,
    alive: Arc<AtomicBool>,
    /// Pesan error fatal (exit code ≠ 0) dari adapter.
    fatal: Arc<Mutex<Option<String>>>,
}

impl Adapter {
    fn spawn(script: &Path, framework: &Path) -> Result<Self, String> {
        let mut child = Command::new("/usr/bin/perl")
            .arg(script)
            .arg(framework)
            .args(["stream", "--micros", "--no-artwork", "--debounce=100"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("gagal menjalankan mediaremote-adapter: {e}"))?;

        let state = Arc::new(Mutex::new(NowPlayingState::default()));
        let alive = Arc::new(AtomicBool::new(true));
        let fatal = Arc::new(Mutex::new(None));
        let stderr_buf = Arc::new(Mutex::new(String::new()));

        if let Some(mut err) = child.stderr.take() {
            let buf = stderr_buf.clone();
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = err.read_to_string(&mut s);
                if let Ok(mut b) = buf.lock() {
                    *b = s;
                }
            });
        }

        let stdout = child.stdout.take().ok_or("stdout adapter tidak tersedia")?;
        {
            let state = state.clone();
            let alive = alive.clone();
            std::thread::Builder::new()
                .name("mediaremote-reader".into())
                .spawn(move || {
                    for line in BufReader::new(stdout).lines() {
                        let Ok(line) = line else { break };
                        if let Ok(mut s) = state.lock() {
                            s.apply_line(&line);
                        }
                    }
                    alive.store(false, Ordering::SeqCst);
                })
                .map_err(|e| e.to_string())?;
        }

        // Tunggu sebentar: error fatal (mis. framework gagal dimuat) muncul segera.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(1500) {
            if let Ok(Some(status)) = child.try_wait() {
                std::thread::sleep(Duration::from_millis(100));
                let err = stderr_buf
                    .lock()
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                return Err(format!("mediaremote-adapter berhenti ({status}): {err}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        Ok(Self {
            child,
            state,
            alive,
            fatal,
        })
    }

    fn check_exit(&mut self) {
        if self.alive.load(Ordering::SeqCst) {
            return;
        }
        if let Ok(Some(status)) = self.child.try_wait() {
            if let Ok(mut f) = self.fatal.lock() {
                if f.is_none() {
                    *f = Some(format!("mediaremote-adapter berhenti ({status})"));
                }
            }
        }
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

pub struct MacProvider {
    adapter: Option<Adapter>,
    adapter_error: Option<String>,
    restarts: u32,
    apple: AppleScriptProvider,
}

impl MacProvider {
    pub fn new() -> Self {
        let mut p = Self {
            adapter: None,
            adapter_error: None,
            restarts: 0,
            apple: AppleScriptProvider,
        };
        p.start_adapter();
        p
    }

    fn start_adapter(&mut self) {
        match adapter_paths() {
            None => {
                self.adapter_error =
                    Some("mediaremote-adapter tidak ada di dalam bundle aplikasi".into());
            }
            Some((script, framework)) => match Adapter::spawn(&script, &framework) {
                Ok(a) => {
                    self.adapter = Some(a);
                    self.adapter_error = None;
                }
                Err(e) => {
                    log::warn!("{e}");
                    self.adapter_error = Some(e);
                }
            },
        }
    }
}

impl MediaProvider for MacProvider {
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String> {
        if let Some(a) = self.adapter.as_mut() {
            a.check_exit();
            if a.alive.load(Ordering::SeqCst) {
                let snap = a
                    .state
                    .lock()
                    .ok()
                    .and_then(|s| s.snapshot(now_epoch_micros()));
                return Ok(snap);
            }
            // Adapter berhenti. Coba hidupkan lagi beberapa kali, lalu pakai cadangan.
            let reason = a
                .fatal
                .lock()
                .ok()
                .and_then(|f| f.clone())
                .unwrap_or_default();
            log::warn!("{reason}");
            self.adapter = None;
            self.adapter_error = Some(reason);
            if self.restarts < 3 {
                self.restarts += 1;
                self.start_adapter();
                return Ok(None);
            }
        }
        match self.apple.poll() {
            Ok(Some(s)) => Ok(Some(s)),
            Ok(None) => match &self.adapter_error {
                // Tidak ada Spotify/Music dan Now Playing sistem tidak tersedia: beri tahu pengguna.
                Some(e) => Err(format!("Hanya Spotify/Music yang bisa dibaca ({e})")),
                None => Ok(None),
            },
            Err(e) => Err(e),
        }
    }

    fn interval(&self) -> Duration {
        if self.adapter.is_some() {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(1000)
        }
    }
}

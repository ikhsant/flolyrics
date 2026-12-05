//! Pembaca OS media session + watcher yang mem-*push* event ke frontend.
//!
//! - Windows: SMTC (`GlobalSystemMediaTransportControlsSessionManager`).
//! - macOS: AppleScript ke Spotify / Music (best-effort, lihat `macos.rs`).
//! - Linux: `playerctl` (MPRIS), berguna untuk pengembangan.
//!
//! Watcher memanggil provider tiap ~500 ms, tetapi hanya mengirim event
//! `media-update` saat ada perubahan berarti (ganti lagu, play/pause, seek).
//! Di antara event, frontend menginterpolasi posisi sendiri.

use crate::clean::clean_track;
use crate::store::TrackQuery;
use serde::Serialize;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod nowplaying;
mod parse;
#[cfg(windows)]
mod smtc;

/// Toleransi selisih posisi (ms) sebelum dianggap seek dan dikirim ulang.
pub const SEEK_THRESHOLD_MS: u64 = 1200;
/// Walau tidak ada perubahan, kirim ulang posisi tiap interval ini saat memutar
/// untuk mengoreksi drift kecil.
pub const RESYNC_INTERVAL_MS: u64 = 15_000;

/// Data mentah dari OS.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaSnapshot {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: Option<u64>,
    /// Posisi saat snapshot diambil (sudah diinterpolasi oleh provider bila perlu).
    pub position_ms: u64,
    pub playing: bool,
    pub source_app: String,
}

impl MediaSnapshot {
    fn same_track(&self, other: &MediaSnapshot) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.album == other.album
            && self.duration_ms == other.duration_ms
    }
}

/// Payload event `media-update` yang dikirim ke frontend.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MediaPayload {
    pub raw_title: String,
    pub raw_artist: String,
    pub source_app: String,
    /// Judul/artis yang sudah dibersihkan + durasi, siap dipakai untuk lookup lirik.
    pub query: TrackQuery,
    /// Kunci unik lagu, dipakai frontend untuk tahu kapan lagu berganti.
    pub track_id: String,
    pub position_ms: u64,
    pub playing: bool,
    /// Waktu (unix ms) saat `position_ms` berlaku. Frontend menambahkan selisih waktunya.
    pub captured_at_ms: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl MediaPayload {
    pub fn from_snapshot(s: &MediaSnapshot, captured_at_ms: u64) -> Self {
        let c = clean_track(&s.title, &s.artist);
        let query = TrackQuery {
            title: c.title,
            artist: c.artist,
            album: (!s.album.trim().is_empty()).then(|| s.album.trim().to_string()),
            duration_ms: s.duration_ms.filter(|d| *d > 0),
        };
        let track_id = format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}",
            s.title,
            s.artist,
            s.album,
            s.duration_ms.unwrap_or(0)
        );
        Self {
            raw_title: s.title.clone(),
            raw_artist: s.artist.clone(),
            source_app: s.source_app.clone(),
            query,
            track_id,
            position_ms: s.position_ms,
            playing: s.playing,
            captured_at_ms,
        }
    }
}

/// Sesuatu yang bisa membaca status media OS.
pub trait MediaProvider: Send {
    /// `Ok(None)` = tidak ada media yang sedang aktif.
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String>;
    /// Interval polling yang disarankan.
    fn interval(&self) -> Duration {
        Duration::from_millis(500)
    }
}

/// Provider untuk OS yang belum didukung.
pub struct NoopProvider;
impl MediaProvider for NoopProvider {
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String> {
        Ok(None)
    }
    fn interval(&self) -> Duration {
        Duration::from_secs(5)
    }
}

pub fn default_provider() -> Box<dyn MediaProvider> {
    #[cfg(windows)]
    {
        Box::new(smtc::SmtcProvider::new())
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacProvider::new())
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::PlayerctlProvider::new())
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Box::new(NoopProvider)
    }
}

/// Logika "apakah perlu kirim event?" — dipisah agar bisa diuji.
#[derive(Default)]
pub struct ChangeDetector {
    last: Option<(MediaSnapshot, u64)>,
    had_media: bool,
    initialized: bool,
}

impl ChangeDetector {
    /// Mengembalikan `Some(payload_or_none)` jika event perlu dikirim.
    pub fn update(&mut self, cur: Option<MediaSnapshot>, now: u64) -> Option<Option<MediaPayload>> {
        let Some(cur) = cur else {
            let emit = self.had_media || !self.initialized;
            self.last = None;
            self.had_media = false;
            self.initialized = true;
            return emit.then_some(None);
        };
        self.initialized = true;
        let emit = match &self.last {
            None => true,
            Some((prev, at)) => {
                let elapsed = now.saturating_sub(*at);
                let expected = if prev.playing {
                    prev.position_ms + elapsed
                } else {
                    prev.position_ms
                };
                !prev.same_track(&cur)
                    || prev.playing != cur.playing
                    || cur.position_ms.abs_diff(expected) > SEEK_THRESHOLD_MS
                    || (cur.playing && elapsed >= RESYNC_INTERVAL_MS)
            }
        };
        self.had_media = true;
        if emit {
            let payload = MediaPayload::from_snapshot(&cur, now);
            self.last = Some((cur, now));
            Some(Some(payload))
        } else {
            None
        }
    }
}

/// Jalankan watcher di thread terpisah. `emit` dipanggil hanya saat ada perubahan.
/// `on_status` dipanggil saat pesan error provider berubah (`None` = normal lagi).
pub fn spawn_watcher<F, S>(mut provider: Box<dyn MediaProvider>, emit: F, on_status: S)
where
    F: Fn(Option<MediaPayload>) + Send + 'static,
    S: Fn(Option<String>) + Send + 'static,
{
    std::thread::Builder::new()
        .name("media-watcher".into())
        .spawn(move || {
            let mut detector = ChangeDetector::default();
            let mut last_err: Option<String> = None;
            loop {
                let (snap, err) = match provider.poll() {
                    Ok(s) => (s, None),
                    Err(e) => (None, Some(e)),
                };
                if err != last_err {
                    if let Some(e) = &err {
                        log::warn!("media provider error: {e}");
                    }
                    on_status(err.clone());
                    last_err = err;
                }
                if let Some(payload) = detector.update(snap, now_ms()) {
                    emit(payload);
                }
                std::thread::sleep(provider.interval());
            }
        })
        .expect("failed to spawn media watcher thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(pos: u64, playing: bool) -> MediaSnapshot {
        MediaSnapshot {
            title: "Queen - Bohemian Rhapsody (Official Video)".into(),
            artist: "Queen Official".into(),
            album: "".into(),
            duration_ms: Some(354_000),
            position_ms: pos,
            playing,
            source_app: "chrome".into(),
        }
    }

    #[test]
    fn emits_on_first_and_changes_only() {
        let mut d = ChangeDetector::default();
        let first = d.update(Some(snap(1000, true)), 10_000).unwrap().unwrap();
        assert_eq!(first.query.title, "Bohemian Rhapsody");
        assert_eq!(first.query.artist, "Queen");
        assert_eq!(first.query.album, None);

        // Posisi maju sesuai waktu → tidak ada event
        assert!(d.update(Some(snap(1500, true)), 10_500).is_none());
        assert!(d.update(Some(snap(3000, true)), 12_000).is_none());
        // Seek → event
        assert!(d.update(Some(snap(60_000, true)), 12_500).is_some());
        // Pause → event
        assert!(d.update(Some(snap(60_100, false)), 12_600).is_some());
        // Tetap pause, posisi sama → tidak ada event
        assert!(d.update(Some(snap(60_100, false)), 20_000).is_none());
    }

    #[test]
    fn emits_on_track_change_and_stop() {
        let mut d = ChangeDetector::default();
        d.update(Some(snap(0, true)), 0);
        let mut other = snap(0, true);
        other.title = "Another".into();
        assert!(d.update(Some(other), 100).is_some());
        assert_eq!(d.update(None, 200), Some(None));
        assert_eq!(d.update(None, 300), None);
    }

    #[test]
    fn initial_none_is_emitted_once() {
        let mut d = ChangeDetector::default();
        assert_eq!(d.update(None, 0), Some(None));
        assert_eq!(d.update(None, 1), None);
    }

    #[test]
    fn periodic_resync_while_playing() {
        let mut d = ChangeDetector::default();
        d.update(Some(snap(0, true)), 0);
        assert!(d
            .update(Some(snap(RESYNC_INTERVAL_MS, true)), RESYNC_INTERVAL_MS)
            .is_some());
    }
}

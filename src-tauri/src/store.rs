//! Penyimpanan lirik lokal.
//!
//! Struktur folder (di app data, mis. `%APPDATA%/com.ikhsant.floatinglyric/lyrics/`):
//!
//! ```text
//! custom/    lirik buatan/editan pengguna. Prioritas tertinggi, tidak pernah ditimpa otomatis.
//! cache/     hasil download LRCLIB. Boleh dihapus kapan saja.
//! notfound/  penanda "tidak ditemukan" (JSON berisi waktu cek). Dicoba lagi setelah 7 hari.
//! settings/  setting per lagu (offset, romaji) dalam JSON kecil.
//! ```
//!
//! Urutan pencarian: `custom/` → `cache/` → (penanda notfound) → LRCLIB.

use serde::{Deserialize, Serialize};
use std::fs;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Berapa lama penanda "tidak ditemukan" berlaku sebelum API dicoba lagi.
pub const NOT_FOUND_TTL_SECS: u64 = 7 * 24 * 60 * 60;
/// Selisih durasi (detik) yang masih dianggap lagu yang sama.
pub const DURATION_TOLERANCE_SECS: u64 = 5;

/// Lagu yang dicari (sudah dibersihkan).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackQuery {
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

impl TrackQuery {
    pub fn duration_secs(&self) -> Option<u64> {
        self.duration_ms
            .filter(|d| *d > 0)
            .map(|d| (d + 500) / 1000)
    }
}

/// Lirik yang diterima dari sumber online.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FetchedLyrics {
    pub synced: Option<String>,
    pub plain: Option<String>,
    pub instrumental: bool,
    pub duration_secs: Option<u64>,
}

impl FetchedLyrics {
    /// Teks terbaik untuk disimpan (synced lebih diutamakan).
    pub fn best_text(&self) -> Option<String> {
        if self.instrumental {
            return Some("[00:00.00]♪ (Instrumental) ♪\n".to_string());
        }
        self.synced
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.plain.clone().filter(|s| !s.trim().is_empty()))
    }
}

/// Sumber lirik online (LRCLIB di produksi, mock di unit test).
pub trait LyricsFetcher {
    fn fetch(
        &self,
        q: &TrackQuery,
    ) -> impl Future<Output = Result<Option<FetchedLyrics>, String>> + Send;
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LyricSource {
    Custom,
    Cache,
    Online,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LyricsResult {
    pub source: LyricSource,
    pub text: String,
    /// Path file di disk (untuk ditampilkan / dibuka pengguna).
    pub path: String,
    /// Ada versi cache (online) yang bisa dipakai untuk "Reset ke versi online".
    pub has_online_version: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum LookupOutcome {
    Found(LyricsResult),
    /// Tidak ada lirik. `retry_after_secs` = sisa waktu sebelum API dicoba lagi.
    #[serde(rename_all = "camelCase")]
    NotFound {
        retry_after_secs: u64,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackSettings {
    #[serde(default)]
    pub offset_ms: i64,
    #[serde(default)]
    pub romaji: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
struct NotFoundMarker {
    checked_at: u64,
    /// Versi app saat penanda dibuat. Setelah update, pencarian dicoba lagi
    /// karena cara mencarinya mungkin sudah lebih baik.
    #[serde(default)]
    app_version: String,
    artist: String,
    title: String,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Ubah teks bebas menjadi nama file yang aman di Windows/macOS/Linux.
pub fn sanitize_filename(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // spasi berlebih
    out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // Windows tidak mengizinkan nama yang diakhiri titik/spasi
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    // batasi panjang (dalam karakter, bukan byte)
    if out.chars().count() > 120 {
        out = out
            .chars()
            .take(120)
            .collect::<String>()
            .trim_end()
            .to_string();
    }
    if out.is_empty() {
        out = "_".to_string();
    }
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = out.split('.').next().unwrap_or("").to_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    out
}

/// Kunci file dasar: `"Artis - Judul"`.
pub fn track_key(q: &TrackQuery) -> String {
    let artist = q.artist.trim();
    let title = q.title.trim();
    if artist.is_empty() {
        sanitize_filename(title)
    } else {
        sanitize_filename(&format!("{artist} - {title}"))
    }
}

/// Ambil tag `[length: mm:ss]` dari teks LRC, dalam detik.
pub fn lrc_length_secs(text: &str) -> Option<u64> {
    for line in text.lines().take(30) {
        let l = line.trim();
        let lower = l.to_lowercase();
        if let Some(rest) = lower.strip_prefix("[length:") {
            let v = rest.trim_end_matches(']').trim();
            let mut parts = v.split(':');
            let a = parts.next()?.trim();
            return match parts.next() {
                Some(b) => {
                    let m: u64 = a.parse().ok()?;
                    let s: f64 = b.trim().parse().ok()?;
                    Some(m * 60 + s.round() as u64)
                }
                None => a.parse::<f64>().ok().map(|s| s.round() as u64),
            };
        }
    }
    None
}

fn with_length_tag(text: &str, secs: Option<u64>) -> String {
    match secs {
        Some(s) if lrc_length_secs(text).is_none() => {
            format!("[length:{:02}:{:02}]\n{}", s / 60, s % 60, text)
        }
        _ => text.to_string(),
    }
}

pub struct LyricStore {
    root: PathBuf,
}

impl LyricStore {
    pub fn new(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        for d in ["custom", "cache", "notfound", "settings"] {
            fs::create_dir_all(root.join(d))?;
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn custom_path(&self, q: &TrackQuery) -> PathBuf {
        self.root
            .join("custom")
            .join(format!("{}.lrc", track_key(q)))
    }

    fn notfound_path(&self, q: &TrackQuery) -> PathBuf {
        self.root
            .join("notfound")
            .join(format!("{}.json", track_key(q)))
    }

    fn settings_path(&self, q: &TrackQuery) -> PathBuf {
        self.root
            .join("settings")
            .join(format!("{}.json", track_key(q)))
    }

    /// Path cache utama dan alternatif (dengan durasi) untuk versi lagu yang
    /// judul/artisnya sama tetapi durasinya berbeda.
    fn cache_candidates(&self, q: &TrackQuery) -> (PathBuf, Option<PathBuf>) {
        let key = track_key(q);
        let dir = self.root.join("cache");
        let main = dir.join(format!("{key}.lrc"));
        let alt = q
            .duration_secs()
            .map(|d| dir.join(format!("{key} ({d}s).lrc")));
        (main, alt)
    }

    fn duration_matches(text: &str, q: &TrackQuery) -> bool {
        match (lrc_length_secs(text), q.duration_secs()) {
            (Some(a), Some(b)) => a.abs_diff(b) <= DURATION_TOLERANCE_SECS,
            _ => true,
        }
    }

    /// Cari lirik di cache yang durasinya cocok.
    fn find_cache(&self, q: &TrackQuery) -> Option<(PathBuf, String)> {
        let (main, _) = self.cache_candidates(q);
        if let Ok(t) = fs::read_to_string(&main) {
            if Self::duration_matches(&t, q) {
                return Some((main, t));
            }
        }
        // Versi alternatif: "Artis - Judul (NNNs).lrc" dengan durasi terdekat.
        let want = q.duration_secs()?;
        let prefix = format!("{} (", track_key(q));
        let mut best: Option<(u64, PathBuf)> = None;
        for entry in fs::read_dir(self.root.join("cache")).ok()?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(secs) = name
                .strip_prefix(&prefix)
                .and_then(|r| r.strip_suffix("s).lrc"))
                .and_then(|n| n.parse::<u64>().ok())
            else {
                continue;
            };
            let diff = secs.abs_diff(want);
            if diff <= DURATION_TOLERANCE_SECS && best.as_ref().is_none_or(|(d, _)| diff < *d) {
                best = Some((diff, entry.path()));
            }
        }
        let (_, path) = best?;
        fs::read_to_string(&path).ok().map(|t| (path, t))
    }

    fn write_cache(
        &self,
        q: &TrackQuery,
        fetched: &FetchedLyrics,
        text: &str,
    ) -> io::Result<PathBuf> {
        let secs = fetched.duration_secs.or(q.duration_secs());
        let body = with_length_tag(text, secs);
        let (main, alt) = self.cache_candidates(q);
        // Jika file utama sudah dipakai versi lain (durasi beda), simpan ke nama alternatif.
        let target = match (fs::read_to_string(&main), alt) {
            (Ok(existing), Some(alt)) if !Self::duration_matches(&existing, q) => alt,
            _ => main,
        };
        write_atomic(&target, &body)?;
        Ok(target)
    }

    /// Status penanda "tidak ditemukan": `Some(sisa_detik)` jika masih berlaku.
    fn notfound_remaining(&self, q: &TrackQuery, now: u64) -> Option<u64> {
        let raw = fs::read_to_string(self.notfound_path(q)).ok()?;
        let m: NotFoundMarker = serde_json::from_str(&raw).ok()?;
        if m.app_version != env!("CARGO_PKG_VERSION") {
            return None;
        }
        let expires = m.checked_at.saturating_add(NOT_FOUND_TTL_SECS);
        (now < expires).then(|| expires - now)
    }

    fn write_notfound(&self, q: &TrackQuery, now: u64) -> io::Result<()> {
        let m = NotFoundMarker {
            checked_at: now,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            artist: q.artist.clone(),
            title: q.title.clone(),
        };
        write_atomic(
            &self.notfound_path(q),
            &serde_json::to_string_pretty(&m).unwrap_or_default(),
        )
    }

    /// Cari lirik lokal saja (custom → cache), tanpa jaringan.
    pub fn lookup_local(&self, q: &TrackQuery) -> Option<LyricsResult> {
        let custom = self.custom_path(q);
        if let Ok(text) = fs::read_to_string(&custom) {
            return Some(LyricsResult {
                source: LyricSource::Custom,
                text,
                path: custom.to_string_lossy().into_owned(),
                has_online_version: self.find_cache(q).is_some(),
            });
        }
        self.find_cache(q).map(|(path, text)| LyricsResult {
            source: LyricSource::Cache,
            text,
            path: path.to_string_lossy().into_owned(),
            has_online_version: true,
        })
    }

    /// Urutan lengkap: custom → cache → penanda notfound → fetch online (lalu simpan ke cache).
    ///
    /// `force_online = true` mengabaikan penanda notfound dan cache (dipakai tombol
    /// "Cari ulang online"), tetapi tetap tidak pernah menyentuh `custom/`.
    pub async fn lookup<F: LyricsFetcher>(
        &self,
        q: &TrackQuery,
        fetcher: &F,
        force_online: bool,
    ) -> Result<LookupOutcome, String> {
        self.lookup_at(q, fetcher, force_online, now_secs()).await
    }

    pub async fn lookup_at<F: LyricsFetcher>(
        &self,
        q: &TrackQuery,
        fetcher: &F,
        force_online: bool,
        now: u64,
    ) -> Result<LookupOutcome, String> {
        if !force_online {
            if let Some(found) = self.lookup_local(q) {
                return Ok(LookupOutcome::Found(found));
            }
            if let Some(remaining) = self.notfound_remaining(q, now) {
                return Ok(LookupOutcome::NotFound {
                    retry_after_secs: remaining,
                });
            }
        }

        let fetched = fetcher.fetch(q).await?;
        match fetched.as_ref().and_then(|f| f.best_text().map(|t| (f, t))) {
            Some((f, text)) => {
                let path = self.write_cache(q, f, &text).map_err(|e| e.to_string())?;
                let _ = fs::remove_file(self.notfound_path(q));
                // Lirik custom tetap menang walau baru saja fetch ulang.
                if let Some(local) = self
                    .lookup_local(q)
                    .filter(|r| r.source == LyricSource::Custom)
                {
                    return Ok(LookupOutcome::Found(local));
                }
                let text = fs::read_to_string(&path).unwrap_or(text);
                Ok(LookupOutcome::Found(LyricsResult {
                    source: LyricSource::Online,
                    text,
                    path: path.to_string_lossy().into_owned(),
                    has_online_version: true,
                }))
            }
            None => {
                self.write_notfound(q, now).map_err(|e| e.to_string())?;
                if let Some(local) = self.lookup_local(q) {
                    return Ok(LookupOutcome::Found(local));
                }
                Ok(LookupOutcome::NotFound {
                    retry_after_secs: NOT_FOUND_TTL_SECS,
                })
            }
        }
    }

    /// Simpan lirik yang dipilih pengguna dari hasil pencarian manual sebagai versi
    /// online (cache) lagu ini. Durasi dicatat memakai durasi lagu yang diputar agar
    /// cocok walau durasi di LRCLIB berbeda. Lirik custom tetap diprioritaskan.
    pub fn save_chosen(&self, q: &TrackQuery, text: &str) -> io::Result<LyricsResult> {
        let fetched = FetchedLyrics {
            duration_secs: q.duration_secs(),
            ..Default::default()
        };
        let path = self.write_cache(q, &fetched, text)?;
        let _ = fs::remove_file(self.notfound_path(q));
        if let Some(local) = self
            .lookup_local(q)
            .filter(|r| r.source == LyricSource::Custom)
        {
            return Ok(local);
        }
        Ok(LyricsResult {
            source: LyricSource::Cache,
            text: fs::read_to_string(&path).unwrap_or_else(|_| text.to_string()),
            path: path.to_string_lossy().into_owned(),
            has_online_version: true,
        })
    }

    /// Simpan lirik custom (hasil editor). Tidak menyentuh cache.
    pub fn save_custom(&self, q: &TrackQuery, text: &str) -> io::Result<PathBuf> {
        let p = self.custom_path(q);
        write_atomic(&p, text)?;
        let _ = fs::remove_file(self.notfound_path(q));
        Ok(p)
    }

    /// Hapus lirik custom → kembali memakai versi online (cache).
    pub fn delete_custom(&self, q: &TrackQuery) -> io::Result<bool> {
        match fs::remove_file(self.custom_path(q)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub fn load_settings(&self, q: &TrackQuery) -> TrackSettings {
        fs::read_to_string(self.settings_path(q))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, q: &TrackQuery, s: &TrackSettings) -> io::Result<()> {
        write_atomic(
            &self.settings_path(q),
            &serde_json::to_string_pretty(s).unwrap_or_default(),
        )
    }
}

/// Tulis ke file sementara lalu rename, agar file tidak setengah jadi jika app tertutup.
fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, contents)?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockFetcher {
        result: Option<FetchedLyrics>,
        calls: AtomicUsize,
    }

    impl MockFetcher {
        fn new(result: Option<FetchedLyrics>) -> Self {
            Self {
                result,
                calls: AtomicUsize::new(0),
            }
        }
        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl LyricsFetcher for MockFetcher {
        fn fetch(
            &self,
            _q: &TrackQuery,
        ) -> impl Future<Output = Result<Option<FetchedLyrics>, String>> + Send {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let r = self.result.clone();
            async move { Ok(r) }
        }
    }

    fn q(dur: Option<u64>) -> TrackQuery {
        TrackQuery {
            title: "Idol".into(),
            artist: "YOASOBI".into(),
            album: None,
            duration_ms: dur,
        }
    }

    fn online(text: &str, dur: Option<u64>) -> FetchedLyrics {
        FetchedLyrics {
            synced: Some(text.into()),
            plain: None,
            instrumental: false,
            duration_secs: dur,
        }
    }

    fn found(o: LookupOutcome) -> LyricsResult {
        match o {
            LookupOutcome::Found(r) => r,
            other => panic!("expected Found, got {other:?}"),
        }
    }

    #[test]
    fn sanitizes_illegal_characters() {
        assert_eq!(
            sanitize_filename("AC/DC - What? *Now*: <yes>|no"),
            "AC_DC - What_ _Now__ _yes__no"
        );
        assert_eq!(sanitize_filename("trailing dots..."), "trailing dots");
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("   "), "_");
        assert_eq!(sanitize_filename(&"あ".repeat(300)).chars().count(), 120);
        assert_eq!(track_key(&q(None)), "YOASOBI - Idol");
    }

    #[test]
    fn parses_length_tag() {
        assert_eq!(
            lrc_length_secs("[ar:x]\n[length: 03:33]\n[00:01.00]a"),
            Some(213)
        );
        assert_eq!(lrc_length_secs("[length:213]"), Some(213));
        assert_eq!(lrc_length_secs("[00:01.00]a"), None);
    }

    #[tokio::test]
    async fn fetches_once_then_uses_cache() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let f = MockFetcher::new(Some(online("[00:01.00]hello", Some(213))));

        let r1 = found(
            store
                .lookup_at(&q(Some(213_000)), &f, false, 1000)
                .await
                .unwrap(),
        );
        assert_eq!(r1.source, LyricSource::Online);
        assert!(r1.text.contains("[length:03:33]"));
        let r2 = found(
            store
                .lookup_at(&q(Some(213_000)), &f, false, 1001)
                .await
                .unwrap(),
        );
        assert_eq!(r2.source, LyricSource::Cache);
        assert_eq!(f.calls(), 1, "cache harus mencegah download ulang");
    }

    #[tokio::test]
    async fn custom_beats_cache_and_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let f = MockFetcher::new(Some(online("[00:01.00]online", None)));
        store.lookup_at(&q(None), &f, false, 0).await.unwrap();
        store.save_custom(&q(None), "[00:01.00]custom").unwrap();

        let r = found(store.lookup_at(&q(None), &f, false, 1).await.unwrap());
        assert_eq!(r.source, LyricSource::Custom);
        assert_eq!(r.text, "[00:01.00]custom");
        assert!(r.has_online_version);

        // Cari ulang online: cache diperbarui, custom tetap menang & tidak tertimpa.
        let r = found(store.lookup_at(&q(None), &f, true, 2).await.unwrap());
        assert_eq!(r.source, LyricSource::Custom);
        assert_eq!(
            fs::read_to_string(store.custom_path(&q(None))).unwrap(),
            "[00:01.00]custom"
        );

        // Reset ke versi online.
        assert!(store.delete_custom(&q(None)).unwrap());
        let r = found(store.lookup_at(&q(None), &f, false, 3).await.unwrap());
        assert_eq!(r.source, LyricSource::Cache);
        assert!(r.text.contains("online"));
    }

    #[tokio::test]
    async fn custom_works_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        store.save_custom(&q(None), "lirik manual").unwrap();
        let f = MockFetcher::new(None);
        let r = found(store.lookup_at(&q(None), &f, false, 0).await.unwrap());
        assert_eq!(r.source, LyricSource::Custom);
        assert_eq!(f.calls(), 0);
    }

    #[tokio::test]
    async fn negative_cache_expires_after_ttl() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let f = MockFetcher::new(None);
        let t0 = 1_000_000;

        let r = store.lookup_at(&q(None), &f, false, t0).await.unwrap();
        assert_eq!(
            r,
            LookupOutcome::NotFound {
                retry_after_secs: NOT_FOUND_TTL_SECS
            }
        );
        assert_eq!(f.calls(), 1);

        // Dalam 7 hari: tidak memanggil API lagi.
        let r = store
            .lookup_at(&q(None), &f, false, t0 + 3600)
            .await
            .unwrap();
        assert_eq!(
            r,
            LookupOutcome::NotFound {
                retry_after_secs: NOT_FOUND_TTL_SECS - 3600
            }
        );
        assert_eq!(f.calls(), 1);

        // Setelah 7 hari: coba lagi.
        store
            .lookup_at(&q(None), &f, false, t0 + NOT_FOUND_TTL_SECS)
            .await
            .unwrap();
        assert_eq!(f.calls(), 2);

        // force_online mengabaikan penanda.
        store
            .lookup_at(&q(None), &f, true, t0 + NOT_FOUND_TTL_SECS + 1)
            .await
            .unwrap();
        assert_eq!(f.calls(), 3);
    }

    #[tokio::test]
    async fn saving_custom_clears_negative_cache() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let f = MockFetcher::new(None);
        store.lookup_at(&q(None), &f, false, 0).await.unwrap();
        store.save_custom(&q(None), "[00:00.00]x").unwrap();
        store.delete_custom(&q(None)).unwrap();
        // penanda sudah dihapus → API dicoba lagi
        store.lookup_at(&q(None), &f, false, 1).await.unwrap();
        assert_eq!(f.calls(), 2);
    }

    #[tokio::test]
    async fn different_duration_versions_get_separate_cache() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let short = MockFetcher::new(Some(online("[00:01.00]radio edit", Some(200))));
        let long = MockFetcher::new(Some(online("[00:01.00]extended", Some(400))));

        store
            .lookup_at(&q(Some(200_000)), &short, false, 0)
            .await
            .unwrap();
        let r = found(
            store
                .lookup_at(&q(Some(400_000)), &long, false, 0)
                .await
                .unwrap(),
        );
        assert!(r.text.contains("extended"));
        assert!(r.path.ends_with("YOASOBI - Idol (400s).lrc"));

        // Keduanya kini dari cache, tanpa fetch lagi.
        let a = found(
            store
                .lookup_at(&q(Some(201_000)), &short, false, 0)
                .await
                .unwrap(),
        );
        let b = found(
            store
                .lookup_at(&q(Some(399_000)), &long, false, 0)
                .await
                .unwrap(),
        );
        assert!(a.text.contains("radio edit") && a.source == LyricSource::Cache);
        assert!(b.text.contains("extended") && b.source == LyricSource::Cache);
        assert_eq!(short.calls() + long.calls(), 2);
    }

    #[tokio::test]
    async fn plain_and_instrumental_fallbacks() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let plain = MockFetcher::new(Some(FetchedLyrics {
            plain: Some("baris satu".into()),
            ..Default::default()
        }));
        let r = found(store.lookup_at(&q(None), &plain, false, 0).await.unwrap());
        assert!(r.text.contains("baris satu"));

        let q2 = TrackQuery {
            title: "Inst".into(),
            ..q(None)
        };
        let inst = MockFetcher::new(Some(FetchedLyrics {
            instrumental: true,
            ..Default::default()
        }));
        let r = found(store.lookup_at(&q2, &inst, false, 0).await.unwrap());
        assert!(r.text.contains("Instrumental"));
    }

    #[tokio::test]
    async fn chosen_lyrics_replace_notfound_and_match_duration() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        let query = q(Some(292_000));
        let none = MockFetcher::new(None);
        assert!(matches!(
            store.lookup_at(&query, &none, false, 0).await.unwrap(),
            LookupOutcome::NotFound { .. }
        ));
        // Pengguna memilih lirik versi album (durasi LRCLIB 267 dtk) secara manual.
        let r = store.save_chosen(&query, "[00:10.00]dipilih").unwrap();
        assert_eq!(r.source, LyricSource::Cache);
        let r = found(store.lookup_at(&query, &none, false, 0).await.unwrap());
        assert!(r.text.contains("dipilih"));
        assert_eq!(none.calls(), 1);

        // Custom tetap menang.
        store.save_custom(&query, "[00:01.00]custom").unwrap();
        let r = store.save_chosen(&query, "[00:10.00]lagi").unwrap();
        assert_eq!(r.source, LyricSource::Custom);
    }

    #[test]
    fn notfound_marker_from_older_version_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        store.write_notfound(&q(None), 100).unwrap();
        assert!(store.notfound_remaining(&q(None), 100).is_some());
        let old = r#"{"checked_at":100,"artist":"YOASOBI","title":"Idol"}"#;
        fs::write(store.notfound_path(&q(None)), old).unwrap();
        assert!(store.notfound_remaining(&q(None), 100).is_none());
    }

    #[test]
    fn settings_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = LyricStore::new(dir.path()).unwrap();
        assert_eq!(store.load_settings(&q(None)), TrackSettings::default());
        let s = TrackSettings {
            offset_ms: -500,
            romaji: Some(true),
        };
        store.save_settings(&q(None), &s).unwrap();
        assert_eq!(store.load_settings(&q(None)), s);
    }
}

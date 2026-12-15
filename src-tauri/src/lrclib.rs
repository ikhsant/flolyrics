//! Klien LRCLIB (https://lrclib.net).
//!
//! 1. `/api/get` dengan judul, artis, album, dan **durasi** (LRCLIB menoleransi ±2 detik).
//! 2. Jika 404, fallback ke `/api/search` lalu pilih hasil terbaik berdasarkan
//!    durasi terdekat dan ketersediaan lirik tersinkron. Jika tidak ada yang durasinya
//!    dekat (mis. video musik YouTube dengan intro panjang), hasil yang judul & artisnya
//!    cocok tetap dipakai.
//! 3. `search_candidates` untuk pencarian manual: daftar hasil yang bisa dipilih pengguna.

use crate::store::{FetchedLyrics, LyricsFetcher, TrackQuery};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::time::Duration;

const BASE: &str = "https://lrclib.net";

/// Pesan error yang ramah untuk ditampilkan di overlay.
fn net_err(ctx: &str, e: reqwest::Error) -> String {
    if e.is_connect() || e.is_timeout() || e.is_request() {
        format!("Tidak bisa terhubung ke LRCLIB, cek koneksi internet ({ctx})")
    } else if let Some(status) = e.status() {
        format!("LRCLIB {ctx} membalas HTTP {status}")
    } else {
        format!("LRCLIB {ctx}: {e}")
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LrcLibTrack {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub track_name: Option<String>,
    #[serde(default)]
    pub artist_name: Option<String>,
    #[serde(default)]
    pub album_name: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub instrumental: bool,
    #[serde(default)]
    pub plain_lyrics: Option<String>,
    #[serde(default)]
    pub synced_lyrics: Option<String>,
}

impl LrcLibTrack {
    fn has_synced(&self) -> bool {
        self.synced_lyrics
            .as_ref()
            .is_some_and(|s| !s.trim().is_empty())
    }
    fn has_any(&self) -> bool {
        self.instrumental
            || self.has_synced()
            || self
                .plain_lyrics
                .as_ref()
                .is_some_and(|s| !s.trim().is_empty())
    }
    fn into_fetched(self) -> FetchedLyrics {
        FetchedLyrics {
            synced: self.synced_lyrics,
            plain: self.plain_lyrics,
            instrumental: self.instrumental,
            duration_secs: self.duration.filter(|d| *d > 0.0).map(|d| d.round() as u64),
        }
    }
}

/// Selisih durasi (detik) yang dianggap versi lagu yang sama.
const DURATION_MATCH_SECS: f64 = 10.0;

fn norm_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Apakah judul & artis hasil LRCLIB cocok dengan lagu yang dicari?
/// Toleran terhadap entri seperti `trackName: "Milet - I still"`.
fn names_match(t: &LrcLibTrack, q: &TrackQuery) -> bool {
    let want_title = norm_key(&q.title);
    let want_artist = norm_key(&q.artist);
    let title = norm_key(t.track_name.as_deref().unwrap_or(""));
    let artist = norm_key(t.artist_name.as_deref().unwrap_or(""));
    if want_title.is_empty() || title.is_empty() {
        return false;
    }
    let title_ok = title == want_title
        || (title.ends_with(&want_title)
            && !want_artist.is_empty()
            && title.contains(&want_artist));
    let artist_ok = want_artist.is_empty()
        || (!artist.is_empty() && (artist.contains(&want_artist) || want_artist.contains(&artist)));
    title_ok && artist_ok
}

fn duration_diff(want: Option<f64>, t: &LrcLibTrack) -> Option<f64> {
    match (want, t.duration) {
        (Some(w), Some(d)) => Some((w - d).abs()),
        _ => None,
    }
}

/// Pilih hasil pencarian terbaik.
///
/// 1. Hasil yang durasinya dekat (≤ 10 detik, atau durasi tidak diketahui).
///    Prioritas: punya synced → selisih durasi terkecil → urutan asli.
/// 2. Jika tidak ada, hasil yang judul & artisnya cocok walau durasinya beda jauh
///    (video musik sering punya intro/outro). Pengguna bisa menggeser offset.
pub fn pick_best(results: Vec<LrcLibTrack>, q: &TrackQuery) -> Option<LrcLibTrack> {
    let want = q.duration_ms.filter(|d| *d > 0).map(|d| d as f64 / 1000.0);
    let all: Vec<(usize, LrcLibTrack)> = results
        .into_iter()
        .enumerate()
        .filter(|(_, t)| t.has_any())
        .collect();
    let (mut close, far): (Vec<_>, Vec<_>) = all
        .into_iter()
        .partition(|(_, t)| duration_diff(want, t).is_none_or(|d| d <= DURATION_MATCH_SECS));
    if close.is_empty() {
        close = far.into_iter().filter(|(_, t)| names_match(t, q)).collect();
    }
    close.sort_by(|(ia, a), (ib, b)| {
        let da = duration_diff(want, a).unwrap_or(0.0);
        let db = duration_diff(want, b).unwrap_or(0.0);
        b.has_synced()
            .cmp(&a.has_synced())
            .then(da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal))
            .then(ia.cmp(ib))
    });
    close.into_iter().next().map(|(_, t)| t)
}

/// Satu hasil pencarian manual yang dikirim ke UI.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchCandidate {
    pub id: i64,
    pub track_name: String,
    pub artist_name: String,
    pub album_name: String,
    pub duration_secs: Option<u64>,
    pub synced: bool,
    pub instrumental: bool,
    /// Teks yang akan dipakai bila dipilih (synced diutamakan).
    pub text: String,
    /// Durasi dekat dengan lagu yang sedang diputar (≤ 10 detik).
    pub duration_match: bool,
}

/// Urutkan & ubah hasil `/api/search` menjadi daftar pilihan. Hasil tanpa lirik dibuang,
/// duplikat (id sama) dibuang. Urutan: durasi cocok → synced → urutan LRCLIB.
pub fn to_candidates(results: Vec<LrcLibTrack>, duration_ms: Option<u64>) -> Vec<SearchCandidate> {
    let want = duration_ms.filter(|d| *d > 0).map(|d| d as f64 / 1000.0);
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(usize, Option<f64>, SearchCandidate)> = Vec::new();
    for (i, t) in results.into_iter().enumerate() {
        if !t.has_any() || !seen.insert(t.id) {
            continue;
        }
        let diff = duration_diff(want, &t);
        let synced = t.has_synced();
        let id = t.id;
        let track_name = t.track_name.clone().unwrap_or_default();
        let artist_name = t.artist_name.clone().unwrap_or_default();
        let album_name = t.album_name.clone().unwrap_or_default();
        let instrumental = t.instrumental;
        let f = t.into_fetched();
        let Some(text) = f.best_text() else { continue };
        out.push((
            i,
            diff,
            SearchCandidate {
                id,
                track_name,
                artist_name,
                album_name,
                duration_secs: f.duration_secs,
                synced,
                instrumental,
                text,
                duration_match: diff.is_some_and(|d| d <= DURATION_MATCH_SECS),
            },
        ));
    }
    out.sort_by(|(ia, _, a), (ib, _, b)| {
        b.duration_match
            .cmp(&a.duration_match)
            .then(b.synced.cmp(&a.synced))
            .then(ia.cmp(ib))
    });
    out.into_iter().map(|(_, _, c)| c).collect()
}

#[derive(Clone)]
pub struct LrcLibClient {
    http: reqwest::Client,
}

impl LrcLibClient {
    pub fn new() -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("FloatingLyric/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { http })
    }

    async fn get(&self, q: &TrackQuery) -> Result<Option<LrcLibTrack>, String> {
        let mut params: Vec<(&str, String)> = vec![
            ("track_name", q.title.clone()),
            ("artist_name", q.artist.clone()),
        ];
        if let Some(album) = q.album.as_ref().filter(|a| !a.trim().is_empty()) {
            params.push(("album_name", album.clone()));
        }
        if let Some(d) = q.duration_secs() {
            params.push(("duration", d.to_string()));
        }
        let res = self
            .http
            .get(format!("{BASE}/api/get"))
            .query(&params)
            .send()
            .await
            .map_err(|e| net_err("get", e))?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let res = res.error_for_status().map_err(|e| net_err("get", e))?;
        let t: LrcLibTrack = res.json().await.map_err(|e| net_err("get", e))?;
        Ok(t.has_any().then_some(t))
    }

    async fn search(&self, params: &[(&str, String)]) -> Result<Vec<LrcLibTrack>, String> {
        let res = self
            .http
            .get(format!("{BASE}/api/search"))
            .query(params)
            .send()
            .await
            .map_err(|e| net_err("search", e))?
            .error_for_status()
            .map_err(|e| net_err("search", e))?;
        res.json().await.map_err(|e| net_err("search", e))
    }

    pub async fn fetch_track(&self, q: &TrackQuery) -> Result<Option<FetchedLyrics>, String> {
        if q.title.trim().is_empty() {
            return Ok(None);
        }
        // Album sering beda antar sumber, jadi coba juga tanpa album.
        if !q.artist.trim().is_empty() {
            if let Some(t) = self.get(q).await? {
                return Ok(Some(t.into_fetched()));
            }
            if q.album.is_some() {
                let no_album = TrackQuery {
                    album: None,
                    ..q.clone()
                };
                if let Some(t) = self.get(&no_album).await? {
                    return Ok(Some(t.into_fetched()));
                }
            }
        }
        let mut params = vec![("track_name", q.title.clone())];
        if !q.artist.trim().is_empty() {
            params.push(("artist_name", q.artist.clone()));
        }
        let mut results = self.search(&params).await?;
        if results.is_empty() && !q.artist.trim().is_empty() {
            // Pencarian bebas sebagai upaya terakhir.
            results = self
                .search(&[("q", format!("{} {}", q.artist, q.title))])
                .await?;
        }
        Ok(pick_best(results, q).map(LrcLibTrack::into_fetched))
    }
}

impl LrcLibClient {
    /// Pencarian manual. `artist` dan/atau `title` boleh kosong (minimal salah satu terisi).
    /// Jika keduanya terisi, gabungkan hasil pencarian terstruktur dan pencarian bebas
    /// agar entri seperti "Artis - Judul" di kolom judul tetap muncul.
    pub async fn search_candidates(
        &self,
        artist: &str,
        title: &str,
        duration_ms: Option<u64>,
    ) -> Result<Vec<SearchCandidate>, String> {
        let artist = artist.trim();
        let title = title.trim();
        let free = format!("{artist} {title}").trim().to_string();
        if free.is_empty() {
            return Ok(Vec::new());
        }
        let mut results = Vec::new();
        if !artist.is_empty() && !title.is_empty() {
            results = self
                .search(&[
                    ("track_name", title.to_string()),
                    ("artist_name", artist.to_string()),
                ])
                .await?;
        }
        results.extend(self.search(&[("q", free)]).await?);
        Ok(to_candidates(results, duration_ms))
    }
}

impl LyricsFetcher for LrcLibClient {
    fn fetch(
        &self,
        q: &TrackQuery,
    ) -> impl Future<Output = Result<Option<FetchedLyrics>, String>> + Send {
        let this = self.clone();
        let q = q.clone();
        async move { this.fetch_track(&q).await }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: i64, dur: f64, synced: bool) -> LrcLibTrack {
        LrcLibTrack {
            id,
            track_name: Some("x".into()),
            artist_name: Some("y".into()),
            album_name: None,
            duration: Some(dur),
            instrumental: false,
            plain_lyrics: Some("plain".into()),
            synced_lyrics: synced.then(|| "[00:01.00]a".into()),
        }
    }

    fn q(ms: Option<u64>) -> TrackQuery {
        TrackQuery {
            title: "x".into(),
            artist: "y".into(),
            album: None,
            duration_ms: ms,
        }
    }

    #[test]
    fn prefers_synced_then_closest_duration() {
        let r = pick_best(
            vec![t(1, 200.0, false), t(2, 205.0, true), t(3, 201.0, true)],
            &q(Some(200_000)),
        );
        assert_eq!(r.unwrap().id, 3);
    }

    #[test]
    fn rejects_far_durations() {
        // Judul/artis beda + durasi jauh → ditolak.
        let r = pick_best(vec![named(1, "lain", "y", 400.0)], &q(Some(200_000)));
        assert!(r.is_none());
        // Judul & artis sama → tetap dipakai walau durasi jauh (video musik).
        let r = pick_best(vec![t(1, 400.0, true)], &q(Some(200_000)));
        assert_eq!(r.unwrap().id, 1);
        let r = pick_best(vec![t(1, 400.0, true)], &q(None));
        assert_eq!(r.unwrap().id, 1);
    }

    fn named(id: i64, title: &str, artist: &str, dur: f64) -> LrcLibTrack {
        LrcLibTrack {
            track_name: Some(title.into()),
            artist_name: Some(artist.into()),
            ..t(id, dur, true)
        }
    }

    #[test]
    fn falls_back_to_name_match_when_duration_far() {
        // Video musik YouTube 4:52, LRCLIB punya versi album 4:27.
        let query = TrackQuery {
            title: "I still".into(),
            artist: "milet".into(),
            album: None,
            duration_ms: Some(292_000),
        };
        let r = pick_best(
            vec![
                named(1, "Something Else", "milet", 290.0),
                named(17140720, "Milet - I still", "Milet", 267.0),
                named(31530142, "I still", "milet", 267.0),
            ],
            &query,
        );
        // "Something Else" durasinya dekat → tetap menang (tier 1).
        assert_eq!(r.unwrap().id, 1);

        let r = pick_best(
            vec![
                named(17140720, "Milet - I still", "Milet", 267.0),
                named(31530142, "I still", "milet", 267.0),
                named(5, "I still", "Another Artist", 267.0),
            ],
            &query,
        );
        assert_eq!(r.unwrap().id, 17140720);

        // Judul berbeda dan durasi jauh → tetap ditolak.
        let r = pick_best(vec![named(9, "Still I", "milet", 200.0)], &query);
        assert!(r.is_none());
    }

    #[test]
    fn candidates_sorted_and_deduped() {
        let mut plain = t(3, 200.0, false);
        plain.plain_lyrics = Some("hanya teks".into());
        let mut empty = t(4, 200.0, false);
        empty.plain_lyrics = None;
        let c = to_candidates(
            vec![
                t(1, 300.0, true),
                plain,
                t(2, 201.0, true),
                t(2, 201.0, true),
                empty,
            ],
            Some(200_000),
        );
        let ids: Vec<i64> = c.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![2, 3, 1]);
        assert!(c[0].duration_match && c[0].synced);
        assert!(!c[2].duration_match);
        assert_eq!(c[1].text, "hanya teks");
    }

    #[test]
    fn deserializes_api_shape() {
        let json = r#"{"id":3396226,"trackName":"I Want to Live","artistName":"Borislav Slavov","albumName":"Baldur's Gate 3","duration":233,"instrumental":false,"plainLyrics":"I feel your breath","syncedLyrics":"[00:17.12] I feel your breath","hasWordSync":false}"#;
        let t: LrcLibTrack = serde_json::from_str(json).unwrap();
        let f = t.into_fetched();
        assert_eq!(f.duration_secs, Some(233));
        assert!(f.synced.unwrap().contains("[00:17.12]"));
    }
}

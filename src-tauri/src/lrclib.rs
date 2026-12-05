//! Klien LRCLIB (https://lrclib.net).
//!
//! 1. `/api/get` dengan judul, artis, album, dan **durasi** (LRCLIB menoleransi ±2 detik).
//! 2. Jika 404, fallback ke `/api/search` lalu pilih hasil terbaik berdasarkan
//!    durasi terdekat dan ketersediaan lirik tersinkron.

use crate::store::{FetchedLyrics, LyricsFetcher, TrackQuery};
use serde::Deserialize;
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

/// Pilih hasil pencarian terbaik. Hasil yang durasinya meleset > 10 detik dibuang
/// (jika durasi diketahui). Prioritas: punya synced → selisih durasi terkecil → urutan asli.
pub fn pick_best(results: Vec<LrcLibTrack>, q: &TrackQuery) -> Option<LrcLibTrack> {
    let want = q.duration_ms.filter(|d| *d > 0).map(|d| d as f64 / 1000.0);
    let mut candidates: Vec<(usize, LrcLibTrack)> = results
        .into_iter()
        .enumerate()
        .filter(|(_, t)| t.has_any())
        .filter(|(_, t)| match (want, t.duration) {
            (Some(w), Some(d)) => (w - d).abs() <= 10.0,
            _ => true,
        })
        .collect();
    candidates.sort_by(|(ia, a), (ib, b)| {
        let da = match (want, a.duration) {
            (Some(w), Some(d)) => (w - d).abs(),
            _ => 0.0,
        };
        let db = match (want, b.duration) {
            (Some(w), Some(d)) => (w - d).abs(),
            _ => 0.0,
        };
        b.has_synced()
            .cmp(&a.has_synced())
            .then(da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal))
            .then(ia.cmp(ib))
    });
    candidates.into_iter().next().map(|(_, t)| t)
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
        let r = pick_best(vec![t(1, 400.0, true)], &q(Some(200_000)));
        assert!(r.is_none());
        let r = pick_best(vec![t(1, 400.0, true)], &q(None));
        assert_eq!(r.unwrap().id, 1);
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

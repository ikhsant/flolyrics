//! Parser keluaran `mediaremote-adapter` (macOS "Now Playing").
//!
//! Adapter dijalankan sebagai `perl mediaremote-adapter.pl <framework> stream --micros --no-artwork`
//! dan mencetak satu JSON per baris:
//!
//! ```json
//! {"type":"data","diff":true,"payload":{"title":"…","elapsedTimeMicros":1234, …}}
//! ```
//!
//! Dengan `diff: true`, payload digabung ke state sebelumnya (kunci bernilai `null`
//! berarti dihapus). Dipisah dari kode macOS agar bisa diuji di semua platform.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use super::MediaSnapshot;
use serde_json::{Map, Value};

/// State "Now Playing" terakhir yang sudah digabung dari stream.
#[derive(Debug, Default, Clone)]
pub struct NowPlayingState {
    data: Map<String, Value>,
}

impl NowPlayingState {
    /// Terapkan satu baris output stream. Mengembalikan `true` jika baris dikenali.
    pub fn apply_line(&mut self, line: &str) -> bool {
        let line = line.trim();
        if line.is_empty() {
            return false;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return false;
        };
        match v {
            Value::Null => {
                self.data.clear();
                true
            }
            Value::Object(obj) => {
                // Bentuk stream: {"type":"data","diff":..,"payload":{..}}
                if obj.contains_key("payload") || obj.get("type").is_some() {
                    if obj
                        .get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|t| t != "data")
                    {
                        return false;
                    }
                    let diff = obj.get("diff").and_then(Value::as_bool).unwrap_or(false);
                    match obj.get("payload") {
                        Some(Value::Object(p)) => self.merge(p, diff),
                        Some(Value::Null) | None => self.data.clear(),
                        _ => return false,
                    }
                } else {
                    // Bentuk `get`: objek payload langsung.
                    self.merge(&obj, false);
                }
                true
            }
            _ => false,
        }
    }

    fn merge(&mut self, payload: &Map<String, Value>, diff: bool) {
        if !diff {
            self.data.clear();
        }
        for (k, v) in payload {
            if v.is_null() {
                self.data.remove(k);
            } else {
                self.data.insert(k.clone(), v.clone());
            }
        }
    }

    pub fn clear(&mut self) {
        self.data.clear();
    }

    fn num(&self, keys: &[&str]) -> Option<f64> {
        keys.iter()
            .find_map(|k| self.data.get(*k).and_then(Value::as_f64))
    }

    fn text(&self, key: &str) -> String {
        self.data
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    }

    /// Ubah state menjadi snapshot. Posisi diinterpolasi ke `now_epoch_micros`.
    pub fn snapshot(&self, now_epoch_micros: i64) -> Option<MediaSnapshot> {
        let title = self.text("title");
        if title.is_empty() {
            return None;
        }
        let playing = self
            .data
            .get("playing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let rate = self
            .num(&["playbackRate"])
            .filter(|r| *r > 0.0)
            .unwrap_or(1.0);
        let duration_us = self.num(&["durationMicros"]).filter(|d| *d > 0.0);
        let mut pos_us = self.num(&["elapsedTimeMicros"]).unwrap_or(0.0).max(0.0);
        if playing {
            if let Some(ts) = self.num(&["timestampEpochMicros"]) {
                let delta = now_epoch_micros as f64 - ts;
                if delta > 0.0 {
                    pos_us += delta * rate;
                }
            }
        }
        if let Some(d) = duration_us {
            pos_us = pos_us.min(d);
        }
        Some(MediaSnapshot {
            title,
            artist: self.text("artist"),
            album: self.text("album"),
            duration_ms: duration_us.map(|d| (d / 1000.0).round() as u64),
            position_ms: (pos_us / 1000.0).round() as u64,
            playing,
            source_app: self.text("bundleIdentifier"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"{"type":"data","diff":false,"payload":{"title":"YOASOBI「アイドル」Official Music Video","artist":"Ayase / YOASOBI","album":"","bundleIdentifier":"com.google.Chrome","playing":true,"playbackRate":1,"durationMicros":213000000,"elapsedTimeMicros":10000000,"timestampEpochMicros":1000000000000}}"#;

    #[test]
    fn parses_full_payload_and_interpolates() {
        let mut s = NowPlayingState::default();
        assert!(s.apply_line(FULL));
        let snap = s.snapshot(1_000_000_000_000 + 2_500_000).unwrap();
        assert_eq!(snap.artist, "Ayase / YOASOBI");
        assert_eq!(snap.source_app, "com.google.Chrome");
        assert_eq!(snap.duration_ms, Some(213_000));
        assert_eq!(snap.position_ms, 12_500);
        assert!(snap.playing);
    }

    #[test]
    fn applies_diffs_and_removals() {
        let mut s = NowPlayingState::default();
        s.apply_line(FULL);
        s.apply_line(r#"{"type":"data","diff":true,"payload":{"playing":false,"elapsedTimeMicros":20000000}}"#);
        let snap = s.snapshot(9_999_999_999_999).unwrap();
        assert!(!snap.playing);
        assert_eq!(snap.position_ms, 20_000, "pause: tanpa interpolasi");
        assert_eq!(snap.artist, "Ayase / YOASOBI", "kunci lama tetap ada");

        s.apply_line(r#"{"type":"data","diff":true,"payload":{"durationMicros":null}}"#);
        assert_eq!(s.snapshot(0).unwrap().duration_ms, None);
    }

    #[test]
    fn handles_empty_and_garbage() {
        let mut s = NowPlayingState::default();
        s.apply_line(FULL);
        assert!(!s.apply_line("not json"));
        assert!(s.snapshot(0).is_some());
        assert!(s.apply_line(r#"{"type":"data","diff":false,"payload":{}}"#));
        assert!(s.snapshot(0).is_none());
        s.apply_line(FULL);
        assert!(s.apply_line("null"));
        assert!(s.snapshot(0).is_none());
    }

    #[test]
    fn accepts_get_style_object_and_clamps() {
        let mut s = NowPlayingState::default();
        s.apply_line(r#"{"title":"X","playing":true,"durationMicros":5000000,"elapsedTimeMicros":4000000,"timestampEpochMicros":0,"bundleIdentifier":"com.apple.Safari"}"#);
        let snap = s.snapshot(60_000_000).unwrap();
        assert_eq!(snap.position_ms, 5000);
    }
}

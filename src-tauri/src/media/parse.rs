//! Parser keluaran perintah eksternal (AppleScript / playerctl).
//! Dipisah dari kode khusus OS agar bisa diuji di semua platform.
#![cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]

use super::MediaSnapshot;

/// Format satu baris, dipisah TAB:
/// `status \t title \t artist \t album \t duration_ms \t position_ms \t source_app`
///
/// `status` berupa `playing` / `paused` / `stopped` (case-insensitive).
/// Baris kosong atau status `none`/`stopped` → `None`.
pub fn parse_tab_line(line: &str) -> Option<MediaSnapshot> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.trim().is_empty() {
        return None;
    }
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 6 {
        return None;
    }
    let status = f[0].trim().to_lowercase();
    if status == "none" || status == "stopped" {
        return None;
    }
    let title = f[1].trim().to_string();
    if title.is_empty() {
        return None;
    }
    let num = |s: &str| -> Option<u64> {
        let s = s.trim().replace(',', ".");
        s.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.round() as u64)
    };
    Some(MediaSnapshot {
        title,
        artist: f[2].trim().to_string(),
        album: f[3].trim().to_string(),
        duration_ms: num(f[4]).filter(|d| *d > 0),
        position_ms: num(f[5]).unwrap_or(0),
        playing: status == "playing",
        source_app: f.get(6).map(|s| s.trim().to_string()).unwrap_or_default(),
    })
}

/// playerctl memberi durasi & posisi dalam mikrodetik.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_playerctl_line(line: &str) -> Option<MediaSnapshot> {
    let f: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
    if f.len() < 6 {
        return None;
    }
    let us_to_ms = |s: &str| {
        s.trim()
            .parse::<u64>()
            .ok()
            .map(|v| v / 1000)
            .unwrap_or(0)
            .to_string()
    };
    let rebuilt = [
        f[0],
        f[1],
        f[2],
        f[3],
        &us_to_ms(f[4]),
        &us_to_ms(f[5]),
        f.get(6).copied().unwrap_or(""),
    ]
    .join("\t");
    parse_tab_line(&rebuilt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_applescript_line() {
        let s = parse_tab_line("playing\tIdol\tYOASOBI\tIdol - Single\t213000\t45123\tSpotify\n")
            .unwrap();
        assert_eq!(s.title, "Idol");
        assert_eq!(s.artist, "YOASOBI");
        assert_eq!(s.duration_ms, Some(213_000));
        assert_eq!(s.position_ms, 45_123);
        assert!(s.playing);
        assert_eq!(s.source_app, "Spotify");
    }

    #[test]
    fn handles_paused_none_and_decimal_comma() {
        let s = parse_tab_line("paused\tA\tB\t\t1000,4\t500,6\tMusic").unwrap();
        assert!(!s.playing);
        assert_eq!(s.duration_ms, Some(1000));
        assert_eq!(s.position_ms, 501);
        assert!(parse_tab_line("none").is_none());
        assert!(parse_tab_line("").is_none());
        assert!(parse_tab_line("stopped\tA\tB\tC\t1\t1\tx").is_none());
        assert!(parse_tab_line("playing\t\tB\tC\t1\t1\tx").is_none());
    }

    #[test]
    fn parses_playerctl_microseconds() {
        let s =
            parse_playerctl_line("Playing\tIdol\tYOASOBI\t\t213000000\t1500000\tspotify").unwrap();
        assert_eq!(s.duration_ms, Some(213_000));
        assert_eq!(s.position_ms, 1500);
        assert!(s.playing);
    }
}

//! Pembersih judul & artis dari OS media session.
//!
//! Sumber seperti YouTube di browser sering mengirim judul seperti
//! `"YOASOBI「アイドル」Official Music Video"` atau
//! `"Artist - Song (Official MV) [HD]"` dengan artis berupa nama channel
//! (`"ArtistVEVO"`, `"Artist - Topic"`). Modul ini mengubahnya menjadi
//! pasangan (artis, judul) yang bersih agar cocok dengan LRCLIB.

use once_cell::sync::Lazy;
use regex::Regex;

/// Kata kunci "sampah" di dalam kurung yang bisa dibuang dari judul.
const JUNK_KEYWORDS: &[&str] = &[
    "official",
    "music video",
    "music clip",
    "video",
    "mv",
    "m/v",
    "lyric",
    "lyrics",
    "audio",
    "visualizer",
    "visualiser",
    "hd",
    "hq",
    "4k",
    "remaster",
    "remastered",
    "explicit",
    "clean",
    "color coded",
    "colour coded",
    "sub español",
    "eng sub",
    "romanized",
    "full ver",
    "full version",
    "pv",
    "1080p",
    "720p",
];

static BRACKETS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\s*(\([^()]*\)|\[[^\[\]]*\]|【[^【】]*】|（[^（）]*）)").unwrap());
static FEAT_TAIL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s+(feat\.?|ft\.?|featuring)\s+.*$").unwrap());
static FEAT_INNER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(feat\.?|ft\.?|featuring)\s").unwrap());
static ARTIST_SPLIT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s*(,|;|/|\s(feat\.?|ft\.?|featuring|x|×|vs\.?)\s).*$").unwrap());
static TOPIC_SUFFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s*-\s*topic$").unwrap());
static VEVO_SUFFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s*vevo$").unwrap());
static OFFICIAL_SUFFIX: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s*(official( channel| youtube channel)?)$").unwrap());
static TRAILING_JUNK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s+(official\s+)?(music\s+video|lyric\s+video|lyrics?|video|audio|mv|m/v|visualizer)$")
        .unwrap()
});
static DASH_REMASTER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s+[-–—]\s+((\d{4}\s+)?(digital(ly)?\s+)?remaster(ed)?|single version|radio edit\b).*$").unwrap()
});
static SPACES: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static JP_QUOTE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(.*?)[「『](.+?)[」』](.*)$").unwrap());
static DASH_SEP: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+[-–—]\s+").unwrap());

/// Hasil pembersihan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanTrack {
    pub artist: String,
    pub title: String,
}

fn collapse(s: &str) -> String {
    SPACES.replace_all(s.trim(), " ").trim().to_string()
}

fn is_junk_segment(inner: &str) -> bool {
    let lower = inner.to_lowercase();
    let lower = lower.trim();
    if lower.is_empty() {
        return true;
    }
    if FEAT_INNER.is_match(lower) {
        return true;
    }
    JUNK_KEYWORDS.iter().any(|k| {
        // cocokkan sebagai kata utuh supaya "(Hdmi Love)" tidak terhapus karena "hd"
        lower
            .split(|c: char| !c.is_alphanumeric() && c != '/')
            .collect::<Vec<_>>()
            .windows(k.split(' ').count())
            .any(|w| w.join(" ") == *k)
    })
}

/// Hapus segmen dalam kurung yang berisi kata kunci sampah
/// (`(Official MV)`, `[HD]`, `(feat. X)`, `(Remastered 2011)`, ...).
fn strip_junk_brackets(s: &str) -> String {
    let mut out = s.to_string();
    // ulangi untuk kurung bersarang / berurutan
    for _ in 0..4 {
        let next = BRACKETS
            .replace_all(&out, |caps: &regex::Captures| {
                let seg = &caps[1];
                let inner: String = seg
                    .chars()
                    .skip(1)
                    .take(seg.chars().count().saturating_sub(2))
                    .collect();
                if is_junk_segment(&inner) {
                    String::new()
                } else {
                    caps[0].to_string()
                }
            })
            .to_string();
        if next == out {
            break;
        }
        out = next;
    }
    out
}

/// Hapus segmen setelah `|` yang berisi sampah, mis. `"Song | Official Video"`.
fn strip_pipe_tail(s: &str) -> String {
    let mut parts: Vec<&str> = s.split('|').collect();
    while parts.len() > 1 && is_junk_segment(parts.last().unwrap()) {
        parts.pop();
    }
    parts.join("|")
}

/// Bersihkan nama artis/channel.
pub fn clean_artist(artist: &str) -> String {
    let mut a = collapse(artist);
    a = TOPIC_SUFFIX.replace(&a, "").to_string();
    a = VEVO_SUFFIX.replace(&a, "").to_string();
    a = OFFICIAL_SUFFIX.replace(&a, "").to_string();
    a = strip_junk_brackets(&a);
    // Ambil artis utama saja: "A, B", "A feat. B", "A x B" -> "A"
    a = ARTIST_SPLIT.replace(&a, "").to_string();
    collapse(&a)
}

fn norm_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Bersihkan judul tanpa mempertimbangkan artis.
pub fn clean_title_only(title: &str) -> String {
    let mut t = collapse(title);
    t = strip_pipe_tail(&t);
    t = strip_junk_brackets(&t);
    t = DASH_REMASTER.replace(&t, "").to_string();
    t = FEAT_TAIL.replace(&t, "").to_string();
    t = TRAILING_JUNK.replace(&t, "").to_string();
    let t = collapse(&t);
    t.trim_matches(|c: char| c == '-' || c == '–' || c == '—' || c.is_whitespace())
        .to_string()
}

/// Bersihkan pasangan judul & artis dari media session.
pub fn clean_track(raw_title: &str, raw_artist: &str) -> CleanTrack {
    let raw_artist_clean = clean_artist(raw_artist);
    let mut artist = raw_artist_clean.clone();
    let mut title = collapse(raw_title);

    // Pola Jepang: ARTIS「JUDUL」sampah
    if let Some(c) = JP_QUOTE.captures(&title.clone()) {
        let before = clean_title_only(&c[1]);
        let inner = collapse(&c[2]);
        if !inner.is_empty() {
            if !before.is_empty() && (artist.is_empty() || is_channel_like(raw_artist, &before)) {
                artist = clean_artist(&before);
            }
            title = inner;
        }
    }

    // Pola "Artis - Judul" (umum di YouTube)
    let parts: Vec<&str> = DASH_SEP.splitn(&title, 2).collect();
    if parts.len() == 2 {
        let left = clean_artist(parts[0]);
        let right = parts[1].to_string();
        if artist.is_empty() || is_channel_like(raw_artist, &left) {
            artist = left;
            title = right;
        }
    }

    let title = clean_title_only(&title);
    let artist = if artist.is_empty() {
        raw_artist_clean
    } else {
        artist
    };
    CleanTrack { artist, title }
}

/// Apakah field artis dari media session terlihat seperti nama channel
/// yang berhubungan dengan `left` (artis yang tertulis di judul)?
fn is_channel_like(raw_artist: &str, left: &str) -> bool {
    let lower = raw_artist.to_lowercase();
    if lower.ends_with("vevo") || lower.ends_with("- topic") || lower.contains("official") {
        return true;
    }
    let a = norm_key(&clean_artist(raw_artist));
    let full = norm_key(raw_artist);
    let l = norm_key(left);
    !a.is_empty() && !l.is_empty() && (a.contains(&l) || l.contains(&a) || full.contains(&l))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ct(t: &str, a: &str) -> (String, String) {
        let c = clean_track(t, a);
        (c.artist, c.title)
    }

    #[test]
    fn removes_official_mv_tags() {
        assert_eq!(clean_title_only("Idol (Official Music Video)"), "Idol");
        assert_eq!(clean_title_only("Idol [Official MV]"), "Idol");
        assert_eq!(clean_title_only("Idol (Lyrics)"), "Idol");
        assert_eq!(clean_title_only("Idol (Lyric Video) [HD]"), "Idol");
        assert_eq!(clean_title_only("Idol 【MV】"), "Idol");
        assert_eq!(clean_title_only("Idol | Official Video"), "Idol");
        assert_eq!(clean_title_only("Idol Official Music Video"), "Idol");
    }

    #[test]
    fn removes_remastered_and_feat() {
        assert_eq!(
            clean_title_only("Bohemian Rhapsody (Remastered 2011)"),
            "Bohemian Rhapsody"
        );
        assert_eq!(clean_title_only("Stay (feat. Justin Bieber)"), "Stay");
        assert_eq!(clean_title_only("Stay ft. Justin Bieber"), "Stay");
        assert_eq!(
            clean_title_only("Stay [feat. Justin Bieber] (Official Audio)"),
            "Stay"
        );
    }

    #[test]
    fn keeps_meaningful_brackets() {
        assert_eq!(
            clean_title_only("Stairway to Heaven (Live)"),
            "Stairway to Heaven (Live)"
        );
        assert_eq!(
            clean_title_only("Song (Acoustic Version)"),
            "Song (Acoustic Version)"
        );
        // "hd" hanya cocok sebagai kata utuh
        assert_eq!(clean_title_only("Song (Hdmi Love)"), "Song (Hdmi Love)");
    }

    #[test]
    fn cleans_artist_channels() {
        assert_eq!(clean_artist("Queen - Topic"), "Queen");
        assert_eq!(clean_artist("TaylorSwiftVEVO"), "TaylorSwift");
        assert_eq!(clean_artist("YOASOBI Official"), "YOASOBI");
        assert_eq!(
            clean_artist("The Kid LAROI, Justin Bieber"),
            "The Kid LAROI"
        );
        assert_eq!(clean_artist("Calvin Harris feat. Rihanna"), "Calvin Harris");
        assert_eq!(clean_artist("Simon & Garfunkel"), "Simon & Garfunkel");
    }

    #[test]
    fn splits_youtube_dash_titles() {
        assert_eq!(
            ct(
                "Queen - Bohemian Rhapsody (Official Video Remastered)",
                "Queen Official"
            ),
            ("Queen".into(), "Bohemian Rhapsody".into())
        );
        assert_eq!(
            ct(
                "Rick Astley - Never Gonna Give You Up (Official Music Video)",
                "Rick Astley"
            ),
            ("Rick Astley".into(), "Never Gonna Give You Up".into())
        );
        assert_eq!(ct("Adele - Hello", ""), ("Adele".into(), "Hello".into()));
    }

    #[test]
    fn keeps_dash_when_artist_unrelated() {
        // Spotify: artis benar, judul mengandung " - " yang memang bagian judul
        assert_eq!(
            ct("Part 1 - The Beginning", "Some Band"),
            ("Some Band".into(), "Part 1 - The Beginning".into())
        );
        // ...tapi akhiran " - Remastered" tetap dibuang
        assert_eq!(
            ct("Smells Like Teen Spirit - Remastered 2021", "Nirvana"),
            ("Nirvana".into(), "Smells Like Teen Spirit".into())
        );
        assert_eq!(
            ct("Here Comes The Sun - 2019 Mix", "The Beatles"),
            ("The Beatles".into(), "Here Comes The Sun - 2019 Mix".into())
        );
    }

    #[test]
    fn japanese_quote_titles() {
        assert_eq!(
            ct("YOASOBI「アイドル」Official Music Video", "Ayase / YOASOBI"),
            ("YOASOBI".into(), "アイドル".into())
        );
        assert_eq!(
            ct("米津玄師『Lemon』", ""),
            ("米津玄師".into(), "Lemon".into())
        );
    }

    #[test]
    fn spotify_style_passthrough() {
        assert_eq!(
            ct("Blinding Lights", "The Weeknd"),
            ("The Weeknd".into(), "Blinding Lights".into())
        );
    }
}

//! macOS (best-effort).
//!
//! Sejak macOS 15.4, framework privat MediaRemote (sumber "Now Playing") tidak
//! lagi bisa dibaca app pihak ketiga. Karena itu versi ini memakai AppleScript
//! langsung ke **Spotify** dan **Apple Music**. Browser (YouTube, dll.) belum
//! didukung di macOS. Saat pertama jalan, macOS akan meminta izin Automation.

use super::parse::parse_tab_line;
use super::{MediaProvider, MediaSnapshot};
use std::process::Command;
use std::time::Duration;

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

pub struct AppleScriptProvider;

impl AppleScriptProvider {
    pub fn new() -> Self {
        Self
    }
}

impl MediaProvider for AppleScriptProvider {
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String> {
        let out = Command::new("osascript")
            .args(["-e", SCRIPT])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(parse_tab_line(&String::from_utf8_lossy(&out.stdout)))
    }

    fn interval(&self) -> Duration {
        Duration::from_millis(1000)
    }
}

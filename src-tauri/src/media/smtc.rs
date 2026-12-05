//! Windows: System Media Transport Controls (SMTC).
//!
//! SMTC hanya memperbarui posisi saat ada perubahan (seek, play/pause), jadi
//! posisi "sekarang" dihitung dari `Position + (now - LastUpdatedTime)`.

use super::{MediaProvider, MediaSnapshot};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

/// Selisih epoch Windows (1601-01-01) dan Unix (1970-01-01) dalam satuan 100 ns.
const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

pub struct SmtcProvider {
    manager: Option<Manager>,
}

impl SmtcProvider {
    pub fn new() -> Self {
        Self { manager: None }
    }

    fn manager(&mut self) -> windows::core::Result<&Manager> {
        if self.manager.is_none() {
            self.manager = Some(Manager::RequestAsync()?.get()?);
        }
        Ok(self.manager.as_ref().expect("manager set above"))
    }

    fn read(session: &Session) -> windows::core::Result<Option<MediaSnapshot>> {
        let props = session.TryGetMediaPropertiesAsync()?.get()?;
        let title = props.Title()?.to_string();
        if title.trim().is_empty() {
            return Ok(None);
        }
        let artist = props.Artist()?.to_string();
        let album = props.AlbumTitle()?.to_string();

        let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;

        let tl = session.GetTimelineProperties()?;
        let start = tl.StartTime()?.Duration;
        let end = tl.EndTime()?.Duration;
        let mut pos = tl.Position()?.Duration - start; // 100 ns
        if playing {
            let last = tl.LastUpdatedTime()?.UniversalTime;
            let now = now_filetime();
            if last > 0 && now > last {
                pos += now - last;
            }
        }
        let dur = end - start;
        if dur > 0 {
            pos = pos.min(dur);
        }
        let to_ms = |v: i64| (v.max(0) / 10_000) as u64;

        let source_app = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();

        Ok(Some(MediaSnapshot {
            title,
            artist,
            album,
            duration_ms: (dur > 0).then(|| to_ms(dur)),
            position_ms: to_ms(pos),
            playing,
            source_app,
        }))
    }
}

fn now_filetime() -> i64 {
    let since_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (since_unix.as_nanos() / 100) as i64 + EPOCH_DIFF_100NS
}

impl MediaProvider for SmtcProvider {
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String> {
        let manager = match self.manager() {
            Ok(m) => m,
            Err(e) => {
                self.manager = None;
                return Err(format!("SMTC manager: {e}"));
            }
        };
        // GetCurrentSession gagal (error) jika tidak ada sesi media sama sekali.
        let session = match manager.GetCurrentSession() {
            Ok(s) => s,
            Err(_) => return Ok(None),
        };
        Self::read(&session).map_err(|e| format!("SMTC read: {e}"))
    }
}

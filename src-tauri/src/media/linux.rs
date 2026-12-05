//! Linux: membaca MPRIS lewat `playerctl` (opsional, untuk pengembangan).

use super::parse::parse_playerctl_line;
use super::{MediaProvider, MediaSnapshot};
use std::process::Command;
use std::time::Duration;

pub struct PlayerctlProvider {
    missing: bool,
}

impl PlayerctlProvider {
    pub fn new() -> Self {
        Self { missing: false }
    }
}

impl MediaProvider for PlayerctlProvider {
    fn poll(&mut self) -> Result<Option<MediaSnapshot>, String> {
        if self.missing {
            return Ok(None);
        }
        let out = Command::new("playerctl")
            .args([
                "metadata",
                "--format",
                "{{lc(status)}}\t{{title}}\t{{artist}}\t{{album}}\t{{mpris:length}}\t{{position}}\t{{playerName}}",
            ])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                Ok(parse_playerctl_line(&String::from_utf8_lossy(&o.stdout)))
            }
            Ok(_) => Ok(None), // tidak ada player aktif
            Err(e) => {
                self.missing = true;
                Err(format!("playerctl tidak tersedia: {e}"))
            }
        }
    }

    fn interval(&self) -> Duration {
        if self.missing {
            Duration::from_secs(10)
        } else {
            Duration::from_millis(700)
        }
    }
}

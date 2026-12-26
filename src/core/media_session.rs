//! GUI-agnostic media session snapshot & position extrapolation clock shared
//! by Linux MPRIS (`mpris`) and Windows SMTC (`media_controls`).
pub use crate::events::MediaCommand as Command;
use std::time::Instant;

/// The published position is corrected when the player's clock drifts this far
/// from what the system extrapolates (a seek, a stall).
const DRIFT: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub id: String,
    pub title: String,
    pub channel: String,
    /// Seconds; 0 for live streams and while unknown.
    pub duration: f64,
    /// How fast the position moves: the speed while playing, 0 otherwise.
    pub rate: f64,
    /// The playback speed, also while paused.
    pub speed: f64,
    pub state: State,
    pub live: bool,
    pub incognito: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

impl Snapshot {
    pub fn can_seek(&self) -> bool {
        !self.live && self.duration > 0.0
    }
}

/// The 16:9 thumbnail, without the letterbox bars of the default one.
pub fn thumbnail_url(id: &str) -> String {
    format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
}

/// Where the published position was last set, to extrapolate it the way the
/// system does and notice when the player's clock jumps away from it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    anchor: Option<(f64, Instant)>,
}

impl Clock {
    pub fn set(&mut self, time: f64) {
        self.anchor = Some((time, Instant::now()));
    }

    /// The position the system shows now.
    pub fn position(&self, rate: f64) -> f64 {
        self.anchor
            .map_or(0.0, |(at, when)| at + when.elapsed().as_secs_f64() * rate)
    }

    /// Whether the player's clock is no longer where the system thinks it is.
    pub fn drifted(&self, rate: f64, time: f64) -> bool {
        self.anchor.is_none() || (self.position(rate) - time).abs() > DRIFT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_tracks_position_and_detects_drift() {
        let mut clock = Clock::default();
        assert!(clock.drifted(1.0, 0.0));
        clock.set(10.0);
        assert!(!clock.drifted(1.0, 10.2));
        assert!(clock.drifted(1.0, 15.0));
    }
}


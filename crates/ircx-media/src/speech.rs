//! Whether somebody is talking, going by how loud they are.
//!
//! It hears the microphone after echo cancellation and noise suppression, and
//! the other side as decoded, so a fan or the call's own speaker counts for
//! little.

use std::time::{Duration, Instant};

use crate::FRAME;

/// The level, as a root mean square, that counts as a voice: about -42 dB.
const LOUD: f32 = 0.008;

/// What is enough to go on counting as one: half that, so that a word trailing
/// off does not flicker.
const STILL_LOUD: f32 = 0.004;

/// How many frames in a row have to be loud, so that a click is not a word.
const FRAMES: u32 = 4;

/// How long somebody goes on counting as talking after the last loud frame:
/// longer than the gaps between words.
const LINGERS: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(crate) struct Speech {
    loud_frames: u32,
    last: Option<Instant>,
}

impl Speech {
    pub(crate) fn hear(&mut self, now: Instant, samples: &[f32]) {
        let enough = match self.talking(now) {
            true => STILL_LOUD,
            false => LOUD,
        };
        for frame in samples.as_chunks::<FRAME>().0 {
            let power = frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32;
            self.loud_frames = match power.sqrt() >= enough {
                true => self.loud_frames.saturating_add(1),
                false => 0,
            };
            if self.loud_frames >= FRAMES {
                self.last = Some(now);
            }
        }
    }

    pub(crate) fn talking(&self, now: Instant) -> bool {
        self.last
            .is_some_and(|last| now.saturating_duration_since(last) < LINGERS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_counts_and_a_click_or_a_hum_does_not() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let tone = |level: f32| -> Vec<f32> {
            (0..FRAME)
                .map(|n| (n as f32 * 0.05).sin() * level)
                .collect()
        };
        let mut speech = Speech::default();
        for step in 0..50 {
            speech.hear(at(step * 10), &tone(0.008));
        }
        speech.hear(at(500), &tone(0.9));
        speech.hear(at(510), &tone(0.0));
        assert!(!speech.talking(at(510)));

        for step in 0..10 {
            speech.hear(at(600 + step * 10), &tone(0.1));
        }
        assert!(speech.talking(at(700)));
        // Through a pause between words, and over once it is longer.
        assert!(speech.talking(at(1050)));
        assert!(!speech.talking(at(1200)));
    }
}

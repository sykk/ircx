//! The sounds around a call, worked out as they are played: a few notes each,
//! so there is no file to ship and nobody else's recording in them.

use std::f64::consts::TAU;

use crate::RATE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The caller's side while the other one rings. Repeats.
    Ringback,
    /// Somebody is calling. Repeats.
    Ringtone,
    /// Somebody is calling while a call is running. Repeats, quietly.
    CallWaiting,
    /// The other side has this one on hold. Repeats, quietly.
    WaitingOnHold,
    /// The call is answered and connected.
    Joined,
    Ended,
    Held,
    Resumed,
    Muted,
    Unmuted,
    /// Somebody else came into the voice room this end is in.
    Arrived,
    /// Somebody else left it.
    Departed,
}

struct Note {
    /// Seconds from the start of the tone.
    at: f64,
    lasts: f64,
    hertz: f64,
    level: f64,
    shape: Shape,
}

#[derive(Clone, Copy)]
enum Shape {
    /// Struck and dying away, as a chime.
    Struck,
    /// Swelling in, held, and let go.
    Sung,
}

const fn struck(at: f64, lasts: f64, hertz: f64, level: f64) -> Note {
    Note {
        at,
        lasts,
        hertz,
        level,
        shape: Shape::Struck,
    }
}

const fn sung(at: f64, lasts: f64, hertz: f64, level: f64) -> Note {
    Note {
        at,
        lasts,
        hertz,
        level,
        shape: Shape::Sung,
    }
}

const A4: f64 = 440.0;
const C5: f64 = 523.25;
const D5: f64 = 587.33;
const E5: f64 = 659.26;
const G5: f64 = 783.99;
const A5: f64 = 880.0;
const D6: f64 = 1174.66;

const RINGBACK: &[Note] = &[sung(0.0, 1.0, A4, 0.06), sung(0.0, 1.0, E5, 0.04)];
const RINGTONE: &[Note] = &[
    struck(0.0, 0.5, D5, 0.2),
    struck(0.16, 0.5, A5, 0.2),
    struck(0.32, 0.5, G5, 0.2),
    struck(0.48, 0.9, D6, 0.18),
    struck(0.96, 0.5, D5, 0.2),
    struck(1.12, 0.5, A5, 0.2),
    struck(1.28, 1.1, G5, 0.2),
];
const CALL_WAITING: &[Note] = &[struck(0.0, 0.25, A5, 0.08), struck(0.2, 0.4, A5, 0.08)];
const WAITING_ON_HOLD: &[Note] = &[struck(0.0, 0.6, D5, 0.05)];
const JOINED: &[Note] = &[
    struck(0.0, 0.25, C5, 0.14),
    struck(0.13, 0.25, E5, 0.14),
    struck(0.26, 0.5, G5, 0.14),
];
const ENDED: &[Note] = &[
    struck(0.0, 0.25, E5, 0.14),
    struck(0.13, 0.25, C5, 0.14),
    struck(0.26, 0.5, A4, 0.16),
];
const MUTED: &[Note] = &[struck(0.0, 0.18, E5, 0.1), struck(0.1, 0.25, A4, 0.1)];
const UNMUTED: &[Note] = &[struck(0.0, 0.18, A4, 0.1), struck(0.1, 0.25, E5, 0.1)];
const ARRIVED: &[Note] = &[struck(0.0, 0.3, G5, 0.08), struck(0.09, 0.4, D6, 0.07)];
const DEPARTED: &[Note] = &[struck(0.0, 0.3, D6, 0.07), struck(0.09, 0.4, G5, 0.08)];
const HELD: &[Note] = &[struck(0.0, 0.2, G5, 0.12), struck(0.12, 0.35, D5, 0.12)];
const RESUMED: &[Note] = &[struck(0.0, 0.2, D5, 0.12), struck(0.12, 0.35, G5, 0.12)];

impl Tone {
    fn notes(self) -> &'static [Note] {
        match self {
            Tone::Ringback => RINGBACK,
            Tone::Ringtone => RINGTONE,
            Tone::CallWaiting => CALL_WAITING,
            Tone::WaitingOnHold => WAITING_ON_HOLD,
            Tone::Joined => JOINED,
            Tone::Ended => ENDED,
            Tone::Held => HELD,
            Tone::Resumed => RESUMED,
            Tone::Muted => MUTED,
            Tone::Unmuted => UNMUTED,
            Tone::Arrived => ARRIVED,
            Tone::Departed => DEPARTED,
        }
    }

    /// How many samples lie between one start and the next, for a tone that
    /// repeats until it is stopped.
    fn every(self) -> Option<usize> {
        let seconds = match self {
            Tone::Ringback => 3.0,
            Tone::Ringtone => 3.2,
            Tone::CallWaiting => 4.0,
            Tone::WaitingOnHold => 8.0,
            Tone::Joined
            | Tone::Ended
            | Tone::Held
            | Tone::Resumed
            | Tone::Muted
            | Tone::Unmuted
            | Tone::Arrived
            | Tone::Departed => return None,
        };
        Some((seconds * f64::from(RATE)) as usize)
    }

    /// The tone's sample `at` samples in, or `None` once it is over.
    pub(crate) fn sample(self, at: usize) -> Option<f32> {
        let at = match self.every() {
            Some(every) => at % every,
            None => at,
        };
        let time = at as f64 / f64::from(RATE);
        let notes = self.notes();
        if self.every().is_none() && notes.iter().all(|note| time >= note.at + note.lasts) {
            return None;
        }
        Some(notes.iter().map(|note| note.sample(time - note.at)).sum())
    }
}

impl Note {
    fn sample(&self, time: f64) -> f32 {
        if !(0.0..self.lasts).contains(&time) {
            return 0.0;
        }
        let left = self.lasts - time;
        // Every note starts and ends at nothing, so none of them clicks.
        let loud = match self.shape {
            Shape::Struck => {
                (time / 0.004).min(1.0) * (-5.0 * time / self.lasts).exp() * (left / 0.02).min(1.0)
            }
            Shape::Sung => (time / 0.05).min(1.0) * (left / 0.1).min(1.0),
        };
        let turn = TAU * self.hertz * time;
        // An overtone and a little of the next, for a voice rounder than a
        // plain sine.
        let voice = (turn.sin() + 0.25 * (2.0 * turn).sin() + 0.08 * (3.0 * turn).sin()) / 1.33;
        (voice * loud * self.level) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Tone; 12] = [
        Tone::Ringback,
        Tone::Ringtone,
        Tone::CallWaiting,
        Tone::WaitingOnHold,
        Tone::Joined,
        Tone::Ended,
        Tone::Held,
        Tone::Resumed,
        Tone::Muted,
        Tone::Unmuted,
        Tone::Arrived,
        Tone::Departed,
    ];

    /// Never clipped, never silence, and never a jump a speaker would click
    /// on, including where a repeat meets its own start.
    #[test]
    fn every_tone_is_audible_and_smooth() {
        for tone in ALL {
            let length = tone.every().map_or(RATE as usize * 2, |every| every * 2);
            let samples: Vec<f32> = (0..length).map_while(|at| tone.sample(at)).collect();
            let peak = samples.iter().fold(0f32, |peak, s| peak.max(s.abs()));
            assert!((0.02..0.6).contains(&peak), "{tone:?} peaks at {peak}");
            let jump = samples
                .windows(2)
                .fold(0f32, |most, pair| most.max((pair[1] - pair[0]).abs()));
            assert!(jump < 0.1, "{tone:?} jumps by {jump}");
            assert!(samples[0].abs() < 1e-6 && samples[samples.len() - 1].abs() < 0.01);
        }
    }

    #[test]
    fn a_cue_is_short_and_a_ring_goes_on() {
        for tone in [
            Tone::Joined,
            Tone::Ended,
            Tone::Held,
            Tone::Resumed,
            Tone::Muted,
            Tone::Unmuted,
            Tone::Arrived,
            Tone::Departed,
        ] {
            let length = (0..).take_while(|at| tone.sample(*at).is_some()).count();
            assert!(length < RATE as usize, "{tone:?} lasts {length} samples");
        }
        for tone in ALL.into_iter().filter(|tone| tone.every().is_some()) {
            assert!(tone.sample(RATE as usize * 600).is_some());
            let every = tone.every().unwrap() as f64 / f64::from(RATE);
            assert!(tone
                .notes()
                .iter()
                .all(|note| note.at + note.lasts <= every));
        }
    }
}

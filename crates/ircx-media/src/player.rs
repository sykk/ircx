//! Plays the sounds around a call on the speaker, apart from the call itself.
//!
//! It has a stream of its own on a thread of its own: nothing here goes
//! through a call's connection, and a speaker that is slow, busy or missing
//! costs the sound and nothing else.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ringbuf::traits::{Observer, Producer, Split};
use ringbuf::{HeapCons, HeapRb};
use tracing::warn;

use crate::devices::{open_speaker, Lost, Shared};
use crate::tones::Tone;
use crate::{MediaError, FRAME, RATE};

/// How far ahead of the speaker the tones are written. More than the speaker
/// gathers before it starts, and little enough that a ring stops when told.
const AHEAD: usize = FRAME * 10;

const TOP_UP_EVERY: Duration = Duration::from_millis(20);

/// How long the speaker stays open after the last tone, for what is still on
/// its way to it.
const LINGER: Duration = Duration::from_millis(300);

/// A speaker that would not open is tried again soon at first, since a call
/// that just ended may still be letting go of it, then now and then for as
/// long as something repeats.
const TRY_AGAIN_SOON: Duration = Duration::from_millis(200);
const TRY_AGAIN_LATER: Duration = Duration::from_secs(2);

/// A cue that could not be played by now is about something already past.
const CUE_KEEPS_FOR: Duration = Duration::from_secs(1);

/// How quickly a tone cut short fades, in samples: 10 ms, enough not to click.
const FADE: usize = FRAME;

/// What should be heard from now on, as a whole: anything playing that is not
/// in it stops.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    /// The speaker's id, or `None` for the system's choice.
    pub output: Option<String>,
    /// Played once. `None` leaves one that is playing to finish.
    pub cue: Option<Tone>,
    /// Played over and over until an order without it.
    pub repeat: Option<Tone>,
}

/// Dropping it stops every sound.
pub struct Player {
    orders: mpsc::Sender<Order>,
}

impl Player {
    pub fn start() -> Result<Self, MediaError> {
        let (orders, inbox) = mpsc::channel();
        thread::Builder::new()
            .name("ircx-call-tones".into())
            .spawn(move || run(&inbox, &TURN, open_speaker))
            .map_err(|error| MediaError::Device(error.to_string()))?;
        Ok(Self { orders })
    }

    /// Never waits, whatever the speaker is doing.
    pub fn play(&self, order: Order) {
        let _ = self.orders.send(order);
    }
}

/// Whose turn the speaker is. Some devices take one stream at a time, and a
/// call must never fail because a ring had the speaker.
pub(crate) struct Turn {
    taken: AtomicBool,
    wanted: AtomicBool,
}

static TURN: Turn = Turn::new();

impl Turn {
    const fn new() -> Self {
        Self {
            taken: AtomicBool::new(false),
            wanted: AtomicBool::new(false),
        }
    }

    /// Has the tones let go of the speaker. False when they did not have it.
    fn ask(&self) -> bool {
        if !self.taken.load(Ordering::SeqCst) {
            return false;
        }
        self.wanted.store(true, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_millis(500);
        while self.taken.load(Ordering::SeqCst) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        true
    }
}

/// For a call that could not have the speaker: whether it is worth another
/// try, because the tones had it and have now let go.
pub(crate) fn give_way() -> bool {
    TURN.ask()
}

/// Says the speaker is taken for as long as it lives.
struct Taken<'a>(&'a Turn);

impl<'a> Taken<'a> {
    fn new(turn: &'a Turn) -> Self {
        turn.wanted.store(false, Ordering::SeqCst);
        turn.taken.store(true, Ordering::SeqCst);
        Self(turn)
    }
}

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.0.taken.store(false, Ordering::SeqCst);
    }
}

/// `S` is the stream, dropped to close it.
fn run<S>(
    orders: &mpsc::Receiver<Order>,
    turn: &Turn,
    mut open: impl FnMut(Option<&str>, Shared<HeapCons<f32>>, Lost) -> Result<(S, String), MediaError>,
) {
    let mut mixer = Mixer::default();
    let mut output: Option<String> = None;
    let mut warned = false;
    // Until the `Player` is dropped.
    while let Ok(order) = orders.recv() {
        output.clone_from(&order.output);
        mixer.take(&order);
        let mut asked = Instant::now();
        while !mixer.done() {
            let (mut tones, speaker) = HeapRb::<f32>::new(RATE as usize / 2).split();
            let lost = Lost::default();
            // Declared before the stream, so the speaker is said to be free
            // only once the stream is closed.
            let taken = Taken::new(turn);
            let stream = open(
                output.as_deref(),
                Arc::new(Mutex::new(speaker)),
                lost.clone(),
            );
            let wait = match stream {
                Ok(stream) => {
                    warned = false;
                    let mut quiet_since = None;
                    loop {
                        match orders.recv_timeout(TOP_UP_EVERY) {
                            Ok(order) => {
                                mixer.take(&order);
                                asked = Instant::now();
                                if order.output != output {
                                    output = order.output;
                                    break;
                                }
                            }
                            Err(RecvTimeoutError::Timeout) => {}
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                        if lost.load(Ordering::Relaxed) || turn.wanted.load(Ordering::SeqCst) {
                            break;
                        }
                        while tones.occupied_len() < AHEAD {
                            let frame: [f32; FRAME] = std::array::from_fn(|_| mixer.next());
                            tones.push_slice(&frame);
                        }
                        if !mixer.done() {
                            quiet_since = None;
                        } else if quiet_since.get_or_insert_with(Instant::now).elapsed() > LINGER {
                            break;
                        }
                    }
                    let gave_way = turn.wanted.load(Ordering::SeqCst);
                    drop(stream);
                    match gave_way {
                        // The call has only now been told it may have it.
                        true => TRY_AGAIN_LATER,
                        false => Duration::ZERO,
                    }
                }
                Err(error) => {
                    if !std::mem::replace(&mut warned, true) {
                        warn!(%error, "a call's sounds have no speaker to play on");
                    }
                    match asked.elapsed() < CUE_KEEPS_FOR {
                        true => TRY_AGAIN_SOON,
                        false => TRY_AGAIN_LATER,
                    }
                }
            };
            drop(taken);
            if wait.is_zero() {
                continue;
            }
            if wait == TRY_AGAIN_LATER {
                mixer.drop_cue();
            }
            mixer.drop_fading();
            if mixer.done() {
                break;
            }
            match orders.recv_timeout(wait) {
                Ok(order) => {
                    output.clone_from(&order.output);
                    mixer.take(&order);
                    asked = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Playing {
    tone: Tone,
    at: usize,
}

impl Playing {
    fn new(tone: Tone) -> Self {
        Self { tone, at: 0 }
    }

    fn next(&mut self) -> Option<f32> {
        let sample = self.tone.sample(self.at)?;
        self.at += 1;
        Some(sample)
    }
}

/// The tones playing, mixed into one line of samples.
#[derive(Default)]
struct Mixer {
    cue: Option<Playing>,
    repeat: Option<Playing>,
    /// Cut short, each with the samples it has left.
    fading: Vec<(Playing, usize)>,
}

impl Mixer {
    fn take(&mut self, order: &Order) {
        if let Some(tone) = order.cue {
            let cut = self.cue.replace(Playing::new(tone));
            self.fade(cut);
        }
        if order.repeat != self.repeat.map(|playing| playing.tone) {
            let cut = std::mem::replace(&mut self.repeat, order.repeat.map(Playing::new));
            self.fade(cut);
        }
    }

    fn fade(&mut self, cut: Option<Playing>) {
        self.fading
            .extend(cut.filter(|cut| cut.at > 0).map(|cut| (cut, FADE)));
    }

    fn next(&mut self) -> f32 {
        let mut mixed = 0.0;
        self.fading.retain_mut(|(playing, left)| {
            let Some(sample) = playing.next().filter(|_| *left > 0) else {
                return false;
            };
            mixed += sample * *left as f32 / FADE as f32;
            *left -= 1;
            true
        });
        if let Some(cue) = &mut self.cue {
            match cue.next() {
                Some(sample) => mixed += sample,
                None => self.cue = None,
            }
        }
        // One that has not started waits for the cue to be over.
        if let Some(repeat) = &mut self.repeat {
            if repeat.at > 0 || self.cue.is_none() {
                mixed += repeat.next().unwrap_or(0.0);
            }
        }
        mixed
    }

    fn done(&self) -> bool {
        self.cue.is_none() && self.repeat.is_none() && self.fading.is_empty()
    }

    fn drop_cue(&mut self) {
        self.cue = None;
    }

    /// With no speaker there is nothing to fade out of.
    fn drop_fading(&mut self) {
        self.fading.clear();
    }
}

#[cfg(test)]
mod tests {
    use ringbuf::traits::Consumer;

    use super::*;

    fn order(cue: Option<Tone>, repeat: Option<Tone>) -> Order {
        Order {
            output: None,
            cue,
            repeat,
        }
    }

    #[test]
    fn a_repeat_goes_on_until_an_order_without_it() {
        let mut mixer = Mixer::default();
        mixer.take(&order(None, Some(Tone::Ringtone)));
        for _ in 0..RATE * 30 {
            mixer.next();
        }
        assert!(!mixer.done());
        // The same again is not a new start.
        let at = mixer.repeat.unwrap().at;
        mixer.take(&order(None, Some(Tone::Ringtone)));
        assert_eq!(mixer.repeat.unwrap().at, at);

        mixer.take(&order(None, None));
        for _ in 0..=FADE {
            mixer.next();
        }
        assert!(mixer.done());
        assert_eq!(mixer.next(), 0.0);
    }

    #[test]
    fn a_repeat_waits_for_the_cue_before_it() {
        let mut mixer = Mixer::default();
        mixer.take(&order(Some(Tone::Held), Some(Tone::Ringback)));
        while mixer.cue.is_some() {
            assert_eq!(mixer.repeat.unwrap().at, 0);
            mixer.next();
        }
        mixer.next();
        assert!(mixer.repeat.unwrap().at > 0);
        // A cue over a repeat already playing does not stop it.
        let at = mixer.repeat.unwrap().at;
        mixer.take(&order(Some(Tone::Held), Some(Tone::Ringback)));
        mixer.next();
        assert_eq!(mixer.repeat.unwrap().at, at + 1);
    }

    /// Speakers that open and close, each handing over its end of the buffer.
    struct Desk {
        orders: mpsc::Sender<Order>,
        opened: mpsc::Receiver<(Option<String>, Shared<HeapCons<f32>>, Lost)>,
        /// How many streams are open now.
        open: Arc<()>,
        /// Nothing can be opened while this is set.
        broken: Arc<AtomicBool>,
        turn: &'static Turn,
        thread: thread::JoinHandle<()>,
    }

    fn desk() -> Desk {
        let (orders, inbox) = mpsc::channel();
        let (tell, opened) = mpsc::channel();
        let (open, broken) = (Arc::new(()), Arc::new(AtomicBool::new(false)));
        let (stream, refuse) = (open.clone(), broken.clone());
        let turn: &'static Turn = Box::leak(Box::new(Turn::new()));
        let thread = thread::spawn(move || {
            run(&inbox, turn, move |chosen, speaker, lost| {
                if refuse.load(Ordering::SeqCst) {
                    return Err(MediaError::Device("busy".into()));
                }
                let _ = tell.send((chosen.map(String::from), speaker, lost));
                Ok((stream.clone(), "Test".into()))
            })
        });
        Desk {
            orders,
            opened,
            open,
            broken,
            turn,
            thread,
        }
    }

    impl Desk {
        fn next_opened(&self) -> (Option<String>, Shared<HeapCons<f32>>, Lost) {
            self.opened
                .recv_timeout(Duration::from_secs(5))
                .expect("a speaker opened")
        }

        /// The thread's closure holds one, and this holds one.
        fn is_open(&self) -> bool {
            Arc::strong_count(&self.open) > 2
        }

        fn closes(&self) {
            let until = Instant::now() + Duration::from_secs(5);
            while self.is_open() {
                assert!(Instant::now() < until, "the speaker is still open");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// Listens as a speaker would for a while, and gives back the loudest.
    fn hear(speaker: &Shared<HeapCons<f32>>, milliseconds: u64) -> f32 {
        let mut peak = 0f32;
        for _ in 0..milliseconds / 10 {
            let mut speaker = speaker.lock().unwrap();
            for sample in speaker.pop_iter().take(FRAME) {
                peak = peak.max(sample.abs());
            }
            drop(speaker);
            thread::sleep(Duration::from_millis(10));
        }
        peak
    }

    #[test]
    fn opens_the_chosen_speaker_and_closes_it_when_the_ring_stops() {
        let desk = desk();
        let ring = Order {
            output: Some("headset".into()),
            cue: None,
            repeat: Some(Tone::Ringtone),
        };
        desk.orders.send(ring).unwrap();
        let (chosen, speaker, _) = desk.next_opened();
        assert_eq!(chosen.as_deref(), Some("headset"));
        assert!(hear(&speaker, 300) > 0.05);

        let stop = Order {
            output: Some("headset".into()),
            ..Order::default()
        };
        desk.orders.send(stop).unwrap();
        hear(&speaker, 200);
        assert_eq!(hear(&speaker, 100), 0.0);
        desk.closes();
    }

    #[test]
    fn a_dropped_player_goes_quiet_mid_ring() {
        let desk = desk();
        desk.orders.send(order(None, Some(Tone::Ringtone))).unwrap();
        desk.next_opened();
        drop(desk.orders);
        desk.thread.join().unwrap();
        assert_eq!(Arc::strong_count(&desk.open), 1);
    }

    #[test]
    fn a_missing_speaker_is_tried_again_while_a_call_rings() {
        let desk = desk();
        desk.broken.store(true, Ordering::SeqCst);
        desk.orders.send(order(None, Some(Tone::Ringtone))).unwrap();
        assert!(desk
            .opened
            .recv_timeout(Duration::from_millis(300))
            .is_err());
        desk.broken.store(false, Ordering::SeqCst);
        let (_, _, lost) = desk.next_opened();
        // Unplugged mid-ring, it moves to whatever is there.
        lost.store(true, Ordering::SeqCst);
        desk.next_opened();

        // With none at all, a stop still leaves nothing to come back later.
        desk.broken.store(true, Ordering::SeqCst);
        desk.orders.send(order(None, None)).unwrap();
        desk.closes();
        desk.broken.store(false, Ordering::SeqCst);
        assert!(desk
            .opened
            .recv_timeout(TRY_AGAIN_LATER + Duration::from_millis(300))
            .is_err());
    }

    #[test]
    fn a_call_gets_the_speaker_from_a_ring() {
        let desk = desk();
        assert!(!desk.turn.ask(), "nothing to give way");
        desk.orders.send(order(None, Some(Tone::Ringtone))).unwrap();
        desk.next_opened();
        assert!(desk.turn.ask());
        assert!(!desk.is_open());
    }
}

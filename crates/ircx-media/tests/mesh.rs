//! A voice room of three on one machine: each joiner offers to everyone
//! already there, and each side hears both of the others.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use ircx_media::{start, Addresses, AudioEnds, AudioPorts, CallMedia, CallSetup, MediaEvent};
use ircx_media::{FRAME, RATE};
use ringbuf::traits::{Consumer, Producer};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout, Instant};

struct Side {
    key: &'static str,
    pitch: f32,
    media: CallMedia,
    events: mpsc::UnboundedReceiver<MediaEvent>,
    ends: AudioEnds,
    seen: Vec<MediaEvent>,
    played: Vec<f32>,
}

impl Side {
    fn new(key: &'static str, pitch: f32) -> Side {
        let (events, heard) = mpsc::unbounded_channel();
        let (ports, ends) = AudioPorts::pair();
        let setup = CallSetup {
            id: "room".into(),
            addresses: Addresses::Only(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]),
            stun: None,
            turn: None,
            relay_only: false,
            video: None,
        };
        Side {
            key,
            pitch,
            media: start(setup, ports, events),
            events: heard,
            ends,
            seen: Vec::new(),
            played: Vec::new(),
        }
    }

    async fn until(&mut self, wanted: impl Fn(&MediaEvent) -> bool) -> MediaEvent {
        if let Some(at) = self.seen.iter().position(&wanted) {
            return self.seen.remove(at);
        }
        loop {
            let event = timeout(Duration::from_secs(10), self.events.recv())
                .await
                .expect("an event in time")
                .expect("the call still running");
            if let MediaEvent::Failed { .. } = event {
                panic!("{}: {event:?}", self.key);
            }
            if wanted(&event) {
                return event;
            }
            self.seen.push(event);
        }
    }

    async fn handshake_for(&mut self, key: &str) -> String {
        let event = self
            .until(|event| matches!(event, MediaEvent::Handshake { peer, .. } if peer == key))
            .await;
        let MediaEvent::Handshake { handshake, .. } = event else {
            unreachable!()
        };
        handshake
    }
}

async fn join(joiner: &mut Side, present: &mut Side) {
    joiner.media.add_peer(present.key.into(), None);
    let offer = joiner.handshake_for(present.key).await;
    present.media.add_peer(joiner.key.into(), Some(offer));
    let answer = present.handshake_for(joiner.key).await;
    joiner.media.complete(present.key.into(), answer);
}

/// Ten milliseconds of a voice: a pitch with its overtones, swelling and
/// fading at a syllable's pace.
fn voice(pitch: f32, step: usize) -> Vec<f32> {
    (0..FRAME)
        .map(|n| {
            let turn = std::f32::consts::TAU * (step * FRAME + n) as f32 / RATE as f32;
            let syllable = (turn * 4.0).sin().max(0.0);
            (1..6)
                .map(|k| (turn * pitch * k as f32).sin() / k as f32)
                .sum::<f32>()
                * syllable
                * 0.3
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_in_a_room_each_hear_the_other_two() {
    let mut a = Side::new("a", 140.0);
    let mut b = Side::new("b", 200.0);
    let mut c = Side::new("c", 260.0);
    join(&mut b, &mut a).await;
    join(&mut c, &mut a).await;
    join(&mut c, &mut b).await;

    for side in [&mut a, &mut b, &mut c] {
        let own = side.key;
        for other in ["a", "b", "c"].into_iter().filter(|other| *other != own) {
            side.until(
                |event| matches!(event, MediaEvent::Connected { peer, .. } if peer == other),
            )
            .await;
        }
    }

    // Each in turn talks for a second and a bit, in real time, and the other
    // two stay quiet.
    let mut chunk = [0.0; FRAME];
    for talker in ["a", "b", "c"] {
        let started = Instant::now();
        for side in [&mut a, &mut b, &mut c] {
            side.played.clear();
        }
        for step in 0..120 {
            sleep_until(started + Duration::from_millis(10) * step as u32).await;
            for side in [&mut a, &mut b, &mut c] {
                let said = match side.key == talker {
                    true => voice(side.pitch, step),
                    false => vec![0.0; FRAME],
                };
                side.ends.microphone.push_slice(&said);
                loop {
                    let read = side.ends.speaker.pop_slice(&mut chunk);
                    side.played.extend_from_slice(&chunk[..read]);
                    if read < FRAME {
                        break;
                    }
                }
            }
        }
        for side in [&a, &b, &c] {
            let settled = &side.played[side.played.len() / 2..];
            let loudness =
                (settled.iter().map(|s| s * s).sum::<f32>() / settled.len().max(1) as f32).sqrt();
            println!("{} hears {talker} at {loudness:.3}", side.key);
            match side.key == talker {
                true => assert!(loudness < 0.002, "{talker} hears itself at {loudness}"),
                false => assert!(loudness > 0.03, "{} hears {talker} at {loudness}", side.key),
            }
        }
    }
}

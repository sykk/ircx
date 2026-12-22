//! A video room of three on one machine: each sends its own picture, and
//! each sees both of the others', told apart by whose they are.
#![cfg(feature = "video")]

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use ircx_media::video::{test_pattern, Frame, Shown, FPS, HEIGHT, WIDTH};
use ircx_media::{start, Addresses, AudioPorts, CallMedia, CallSetup, MediaEvent, VideoLink};
use tokio::sync::mpsc;
use tokio::time::{timeout, Instant};

struct Side {
    key: &'static str,
    media: CallMedia,
    events: mpsc::UnboundedReceiver<MediaEvent>,
    shown: mpsc::Receiver<Shown>,
    seen: Vec<MediaEvent>,
}

impl Side {
    /// A side whose camera shows one flat grey, so each side's picture has
    /// a brightness of its own.
    fn new(key: &'static str, grey: u8) -> Side {
        let (events, heard) = mpsc::unbounded_channel();
        let (camera_in, camera) = std::sync::mpsc::sync_channel::<Frame>(2);
        let (screen, shown) = mpsc::channel(8);
        let picture = flat(grey);
        std::thread::spawn(move || loop {
            if camera_in.send(picture.clone()).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1000 / u64::from(FPS)));
        });
        let setup = CallSetup {
            id: "room".into(),
            addresses: Addresses::Only(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]),
            stun: None,
            turn: None,
            relay_only: false,
            video: Some(VideoLink {
                camera: Some(camera),
                screen,
            }),
        };
        Side {
            key,
            media: start(setup, AudioPorts::pair().0, events),
            events: heard,
            shown,
            seen: Vec::new(),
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

fn flat(grey: u8) -> Frame {
    let mut frame = test_pattern(WIDTH, HEIGHT, 0);
    let luma = (WIDTH * HEIGHT) as usize;
    frame.data[..luma].fill(grey);
    frame.data[luma..].fill(128);
    frame
}

async fn join(joiner: &mut Side, present: &mut Side) {
    joiner.media.add_peer(present.key.into(), None);
    let offer = joiner.handshake_for(present.key).await;
    present.media.add_peer(joiner.key.into(), Some(offer));
    let answer = present.handshake_for(joiner.key).await;
    joiner.media.complete(present.key.into(), answer);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_in_a_room_each_see_the_other_two() {
    let greys = [("a", 60), ("b", 130), ("c", 200)];
    let mut a = Side::new("a", 60);
    let mut b = Side::new("b", 130);
    let mut c = Side::new("c", 200);
    join(&mut b, &mut a).await;
    join(&mut c, &mut a).await;
    join(&mut c, &mut b).await;

    for side in [&mut a, &mut b, &mut c] {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut last: HashMap<String, Frame> = HashMap::new();
        let mut count: HashMap<String, usize> = HashMap::new();
        while count.len() < 2 || count.values().any(|n| *n < 12) {
            let picture = tokio::time::timeout_at(deadline, side.shown.recv())
                .await
                .unwrap_or_else(|_| panic!("{} saw only {count:?}", side.key))
                .expect("pictures");
            assert_ne!(picture.peer, side.key, "{} sees itself", side.key);
            *count.entry(picture.peer.clone()).or_default() += 1;
            last.insert(picture.peer, picture.frame);
        }
        for (peer, frame) in &last {
            let expected = greys.iter().find(|(key, _)| key == peer).unwrap().1;
            assert!(
                frame.brightness().abs_diff(expected) < 8,
                "{} sees {peer} at {} against {expected}",
                side.key,
                frame.brightness()
            );
        }
    }
}

//! Two calls on one machine talking over loopback: the handshakes cross by
//! hand, as IRC would carry them, and a tone spoken into one comes out of the
//! other.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use ircx_media::{start, Addresses, AudioPorts, CallSetup, MediaEvent, FRAME, RATE};
use ringbuf::traits::{Consumer, Producer};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

const TONE: f32 = 440.0;

fn loopback() -> Addresses {
    Addresses::Only(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
}

async fn next(events: &mut mpsc::UnboundedReceiver<MediaEvent>) -> MediaEvent {
    timeout(Duration::from_secs(10), events.recv())
        .await
        .expect("an event in time")
        .expect("the call still running")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tone_said_on_one_side_is_heard_on_the_other() {
    let (events_a, mut heard_a) = mpsc::unbounded_channel();
    let (events_b, mut heard_b) = mpsc::unbounded_channel();
    let (ports_a, mut ends_a) = AudioPorts::pair();
    let (ports_b, mut ends_b) = AudioPorts::pair();

    // The side that answered the ring offers.
    let answered = start(
        CallSetup {
            id: "call".into(),
            addresses: loopback(),
            stun: None,
            turn: None,
            relay_only: false,
            video: None,
        },
        ports_a,
        events_a,
    );
    answered.add_peer("caller".into(), None);
    let MediaEvent::Handshake {
        handshake: offer, ..
    } = next(&mut heard_a).await
    else {
        panic!("the offer first");
    };
    assert!(offer.len() < 3000, "{} characters", offer.len());

    let caller = start(
        CallSetup {
            id: "call".into(),
            addresses: loopback(),
            stun: None,
            turn: None,
            relay_only: false,
            video: None,
        },
        ports_b,
        events_b,
    );
    caller.add_peer("answered".into(), Some(offer));
    let MediaEvent::Handshake {
        handshake: answer, ..
    } = next(&mut heard_b).await
    else {
        panic!("the answer first");
    };
    answered.complete("caller".into(), answer);

    assert_eq!(
        next(&mut heard_a).await,
        MediaEvent::Connected {
            id: "call".into(),
            peer: "caller".into()
        }
    );
    assert_eq!(
        next(&mut heard_b).await,
        MediaEvent::Connected {
            id: "call".into(),
            peer: "answered".into()
        }
    );

    // Two seconds of a tone, in real time, into the answering side.
    let mut played = Vec::new();
    let mut chunk = [0.0; FRAME];
    for n in 0..200 {
        let tone: Vec<f32> = (0..FRAME)
            .map(|i| {
                let t = (n * FRAME + i) as f32 / RATE as f32;
                (t * TONE * std::f32::consts::TAU).sin() * 0.3
            })
            .collect();
        ends_a.microphone.push_slice(&tone);
        sleep(Duration::from_millis(10)).await;
        loop {
            let read = ends_b.speaker.pop_slice(&mut chunk);
            played.extend_from_slice(&chunk[..read]);
            if read < FRAME {
                break;
            }
        }
    }
    // Nothing goes the other way but silence.
    while ends_a.speaker.pop_slice(&mut chunk) > 0 {}

    // Most of it arrived, and it is the tone: loud enough, and crossing zero
    // about twice per cycle.
    assert!(played.len() > RATE as usize, "{} samples", played.len());
    let settled = &played[played.len() / 2..];
    let loudness = (settled.iter().map(|s| s * s).sum::<f32>() / settled.len() as f32).sqrt();
    assert!(loudness > 0.02, "loudness {loudness}");
    let crossings = settled
        .windows(2)
        .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
        .count();
    let seconds = settled.len() as f32 / RATE as f32;
    let frequency = crossings as f32 / 2.0 / seconds;
    println!(
        "heard {} samples, loudness {loudness:.3}, {frequency:.0} Hz",
        played.len()
    );
    assert!((380.0..500.0).contains(&frequency), "{frequency} Hz");
}

#[tokio::test]
async fn a_handshake_that_is_not_one_fails_the_call() {
    let (events, mut heard) = mpsc::unbounded_channel();
    let (ports, _ends) = AudioPorts::pair();
    let media = start(
        CallSetup {
            id: "call".into(),
            addresses: loopback(),
            stun: None,
            turn: None,
            relay_only: false,
            video: None,
        },
        ports,
        events,
    );
    media.add_peer("caller".into(), Some("bm90IGFuIG9mZmVy".into()));
    assert!(matches!(
        next(&mut heard).await,
        MediaEvent::Failed { peer: Some(_), .. }
    ));
}

/// Opens this machine's own microphone and speaker for a moment. Ignored,
/// since a build machine may have neither: `cargo test -- --ignored`.
#[test]
#[ignore]
fn opens_the_default_devices() {
    let devices = ircx_media::devices::list();
    println!("inputs: {:?}", devices.inputs);
    println!("outputs: {:?}", devices.outputs);
    #[cfg(feature = "video")]
    println!("cameras: {:?}", ircx_media::camera::list());
    let (_ports, _sound) = ircx_media::devices::open(None, None).expect("the default devices");
    std::thread::sleep(Duration::from_millis(500));
}

/// Opens this machine's microphone alone and prints its level for a second.
/// Ignored: it needs a microphone.
#[test]
#[ignore]
fn the_microphone_test_hears_a_level() {
    let listening = ircx_media::devices::listen(None).expect("a microphone");
    let mut loudest = 0f32;
    for _ in 0..25 {
        std::thread::sleep(std::time::Duration::from_millis(40));
        let level = listening.level();
        assert!((0.0..=1.0).contains(&level), "{level}");
        loudest = loudest.max(level);
    }
    println!("loudest level heard: {loudest}");
}

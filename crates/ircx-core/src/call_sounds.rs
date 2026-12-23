//! Which sound a call makes, and when it stops.
//!
//! One of these hears about every network's calls, because the speaker is one
//! speaker: a ring on one network has to know about the call running on
//! another. It works on a thread of its own and only listens, so nothing a
//! call does waits for its sounds. What repeats is worked out afresh from the
//! calls there are each time one changes, so a ring cannot outlive its call.

use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Timelike;
use std::collections::HashMap;

use ircx_ipc::{Call, CallDirection, CallEndReason, CallState, RingRules, VoiceRoom};
use ircx_media::player::{Order, Player};
use ircx_media::Tone;
use ircx_store::Store;
use tracing::warn;

use crate::casemap::CaseMapping;

/// The longest one call rings aloud, longer than a session lets it ring. Only
/// a session that died without a word about its calls gets this far.
const RINGS_FOR: Duration = Duration::from_secs(60);

/// The longest the tone for somebody on hold goes on.
const WAITS_FOR: Duration = Duration::from_secs(15 * 60);

enum Told {
    Call(Box<Call>),
    Room(String, Option<Box<VoiceRoom>>),
    Rules(RingRules),
    /// Something in the store that a sound goes by was changed.
    Settings,
    Quit,
}

pub struct CallSounds {
    tell: mpsc::Sender<Told>,
}

impl CallSounds {
    /// Opens no device until there is something to play.
    pub fn start(store: Arc<Store>) -> Self {
        let (tell, told) = mpsc::channel();
        let listening = thread::Builder::new()
            .name("ircx-call-sounds".into())
            .spawn(move || listen(&told, &store));
        if let Err(error) = listening {
            warn!(%error, "calls will make no sounds");
        }
        Self { tell }
    }

    pub fn call_changed(&self, call: &Call) {
        self.say(Told::Call(Box::new(call.clone())));
    }

    pub fn room_changed(&self, network: &str, channel: &str, room: Option<&VoiceRoom>) {
        let key = format!("{network} {}", channel.to_lowercase());
        self.say(Told::Room(key, room.cloned().map(Box::new)));
    }

    /// The window's own rules about when to be quiet.
    pub fn set_ring_rules(&self, rules: RingRules) {
        self.say(Told::Rules(rules));
    }

    pub fn settings_changed(&self) {
        self.say(Told::Settings);
    }

    /// Goes quiet for good, for a client that is closing.
    pub fn quit(&self) {
        self.say(Told::Quit);
    }

    fn say(&self, told: Told) {
        // Refused only after `quit`, or where the thread never started.
        let _ = self.tell.send(told);
    }
}

fn listen(told: &mpsc::Receiver<Told>, store: &Store) {
    let mut sounds = Sounds::default();
    let mut player: Option<Player> = None;
    loop {
        let heard = match sounds.runs_out() {
            Some(at) => told.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => told
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        let now = Instant::now();
        let cue = match heard {
            // Talking, several times a minute, sounds like nothing.
            Ok(Told::Call(call)) if sounds.knows(&call) => continue,
            Ok(Told::Call(call)) => sounds.changed(&call, now),
            Ok(Told::Room(key, room)) => match sounds.room_changed(key, room.map(|room| *room)) {
                Some(tone) => Some(tone),
                None => continue,
            },
            Ok(Told::Rules(rules)) => {
                sounds.rules = rules;
                None
            }
            Ok(Told::Settings) | Err(mpsc::RecvTimeoutError::Timeout) => None,
            Ok(Told::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let order = sounds.order(cue, now, minute_of_day(), store);
        if player.is_none() && (order.cue.is_some() || order.repeat.is_some()) {
            player = Player::start()
                .inspect_err(|error| warn!(%error, "a call's sound could not be played"))
                .ok();
        }
        if let Some(player) = &player {
            player.play(order);
        }
    }
}

/// Minutes since midnight where the reader is.
fn minute_of_day() -> u32 {
    let now = chrono::Local::now();
    now.hour() * 60 + now.minute()
}

/// The calls that have not ended, and what is quiet.
#[derive(Default)]
struct Sounds {
    calls: Vec<Heard>,
    rules: RingRules,
    /// The voice rooms this end is in, as last heard.
    rooms: HashMap<String, VoiceRoom>,
}

struct Heard {
    call: Call,
    /// When it came to be doing what it does now.
    since: Instant,
}

impl Heard {
    fn lasted(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.since)
    }

    fn rings_out(&self) -> bool {
        matches!(self.call.state, CallState::Calling | CallState::Ringing)
    }

    fn rings_here(&self) -> bool {
        self.call.state == CallState::Incoming
    }

    /// Kept waiting by the other side alone.
    fn waits(&self) -> bool {
        self.call.state == CallState::Active && self.call.peer_held
    }

    fn may_last(&self) -> Option<Duration> {
        match () {
            () if self.rings_out() || self.rings_here() => Some(RINGS_FOR),
            () if self.waits() => Some(WAITS_FOR),
            () => None,
        }
    }

    fn current(&self, now: Instant) -> bool {
        self.may_last().is_none_or(|limit| self.lasted(now) < limit)
    }
}

impl Sounds {
    /// Whether this says nothing new about what a call is doing, or with whom.
    fn knows(&self, call: &Call) -> bool {
        let doing = |call: &Call| (call.state, call.peer_held, call.muted);
        self.calls.iter().any(|Heard { call: held, .. }| {
            (&held.id, &held.network, &held.peer) == (&call.id, &call.network, &call.peer)
                && doing(held) == doing(call)
        })
    }

    /// Takes in what a call is doing now, and says what that sounds like, once.
    fn changed(&mut self, call: &Call, now: Instant) -> Option<Tone> {
        let at = self
            .calls
            .iter()
            .position(|heard| heard.call.id == call.id && heard.call.network == call.network);
        if call.state == CallState::Ended {
            let before = self.calls.swap_remove(at?).call;
            // One nobody here picked up only stops ringing.
            let part_of_it = before.direction == CallDirection::Outgoing || call.answered;
            return (part_of_it && call.ended != Some(CallEndReason::Elsewhere))
                .then_some(Tone::Ended);
        }
        let Some(at) = at else {
            self.calls.push(Heard {
                call: call.clone(),
                since: now,
            });
            return None;
        };
        let heard = &mut self.calls[at];
        let before = std::mem::replace(&mut heard.call, call.clone());
        if (before.state, before.peer_held) == (call.state, call.peer_held) {
            return match (call.state, before.muted, call.muted) {
                (CallState::Active, false, true) => Some(Tone::Muted),
                (CallState::Active, true, false) => Some(Tone::Unmuted),
                _ => None,
            };
        }
        heard.since = now;
        match (before.state, call.state) {
            (
                CallState::Calling
                | CallState::Ringing
                | CallState::Incoming
                | CallState::Connecting,
                CallState::Active,
            ) => Some(Tone::Joined),
            (CallState::Active, CallState::OnHold) => Some(Tone::Held),
            (CallState::OnHold, CallState::Active) => Some(Tone::Resumed),
            _ => match (before.peer_held, call.peer_held) {
                (false, true) => Some(Tone::Held),
                (true, false) => Some(Tone::Resumed),
                _ => None,
            },
        }
    }

    /// Takes in what a voice room is now, and says what that sounds like.
    fn room_changed(&mut self, key: String, room: Option<VoiceRoom>) -> Option<Tone> {
        let room = room.filter(|room| room.joined);
        let before = match &room {
            Some(room) => self.rooms.insert(key, room.clone()),
            None => self.rooms.remove(&key),
        };
        let (before, after) = match (before, room) {
            (None, None) => return None,
            (None, Some(_)) => return Some(Tone::Joined),
            (Some(_), None) => return Some(Tone::Ended),
            (Some(before), Some(after)) => (before, after),
        };
        let went_quiet = match () {
            () if before.deafened != after.deafened => Some(after.deafened),
            () if before.muted != after.muted => Some(after.muted),
            () => None,
        };
        if let Some(quiet) = went_quiet {
            return Some(if quiet { Tone::Muted } else { Tone::Unmuted });
        }
        let nicks = |room: &VoiceRoom| -> Vec<String> {
            let mut nicks: Vec<_> = room.people.iter().map(|p| p.nick.to_lowercase()).collect();
            nicks.sort();
            nicks
        };
        let (was, is) = (nicks(&before), nicks(&after));
        match () {
            () if is.iter().any(|nick| !was.contains(nick)) => Some(Tone::Arrived),
            () if was.iter().any(|nick| !is.contains(nick)) => Some(Tone::Departed),
            () => None,
        }
    }

    /// What repeats now. Somebody calling comes before everything else, and
    /// is quieter for a person who is talking.
    fn repeating(&self, now: Instant, may_ring: impl Fn(&Call) -> bool) -> Option<Tone> {
        let any = |doing: fn(&Heard) -> bool| {
            self.calls
                .iter()
                .any(|heard| doing(heard) && heard.current(now))
        };
        let talking =
            any(|heard| matches!(heard.call.state, CallState::Active | CallState::Connecting));
        let ringing = self
            .calls
            .iter()
            .any(|heard| heard.rings_here() && heard.current(now) && may_ring(&heard.call));
        match () {
            () if ringing && talking => Some(Tone::CallWaiting),
            () if ringing => Some(Tone::Ringtone),
            () if any(Heard::waits) => Some(Tone::WaitingOnHold),
            // Talking to one person while another is rung.
            () if talking => None,
            () if any(Heard::rings_out) => Some(Tone::Ringback),
            () => None,
        }
    }

    /// When the next repeating sound has gone on for as long as it may.
    fn runs_out(&self) -> Option<Instant> {
        let now = Instant::now();
        self.calls
            .iter()
            .filter(|heard| heard.current(now))
            .filter_map(|heard| Some(heard.since + heard.may_last()?))
            .min()
    }

    fn order(&self, cue: Option<Tone>, now: Instant, minute: u32, store: &Store) -> Order {
        let settings = store.call_settings().unwrap_or_else(|error| {
            warn!(%error, "could not read the call settings; using the usual sounds");
            ircx_ipc::CallSettings::default()
        });
        let on = settings.sounds;
        Order {
            output: settings.output,
            cue: cue.filter(|_| on),
            repeat: self
                .repeating(now, |call| self.may_ring(call, minute, store))
                .filter(|_| on),
        }
    }

    /// Whether this person calling may be heard, by the rules that keep a
    /// notification quiet. The call itself is shown either way.
    fn may_ring(&self, call: &Call, minute: u32, store: &Store) -> bool {
        // The session knows its server's own case mapping; this is the one a
        // server that does not say is taken to use.
        let is_them = |nick: &String| CaseMapping::Rfc1459.equal(nick, &call.peer);
        let quiet_hours = self
            .rules
            .quiet_hours
            .as_ref()
            .is_some_and(|hours| is_quiet(&hours.start, &hours.end, minute));
        let silenced = self
            .rules
            .silenced
            .iter()
            .any(|quiet| quiet.network == call.network && is_them(&quiet.target));
        // An empty target is the whole network.
        let muted = store
            .muted_targets(&call.network)
            .unwrap_or_default()
            .iter()
            .any(|target| target.is_empty() || is_them(target));
        let hushed = store.hushed_nicks().unwrap_or_default().iter().any(is_them);
        !(quiet_hours || silenced || muted || hushed)
    }
}

/// Whether `minute` is in the hours from `start` to `end`, which may pass
/// midnight. The start is in them and the end is not.
fn is_quiet(start: &str, end: &str, minute: u32) -> bool {
    let (Some(start), Some(end)) = (minutes(start), minutes(end)) else {
        return false;
    };
    match start <= end {
        true => (start..end).contains(&minute),
        false => minute >= start || minute < end,
    }
}

/// `22:30` as minutes since midnight.
fn minutes(clock: &str) -> Option<u32> {
    let (hour, minute) = clock.split_once(':')?;
    let (hour, minute) = (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

#[cfg(test)]
mod tests {
    use ircx_ipc::{CallSettings, IrcxEvent, QuietConversation, QuietHours};

    use super::*;
    use crate::calls::tests::{from, session, HANDSHAKE};
    use crate::session::{Action, SessionState};

    const NOON: u32 = 12 * 60;

    /// Sessions, and the sounds their calls make.
    struct Room {
        sounds: Sounds,
        store: Store,
        now: Instant,
        minute: u32,
        /// Every cue so far.
        cues: Vec<Tone>,
    }

    impl Room {
        fn new() -> Self {
            Self {
                sounds: Sounds::default(),
                store: Store::open_in_memory().unwrap(),
                now: Instant::now(),
                minute: NOON,
                cues: Vec::new(),
            }
        }

        /// Hears what a session did about its calls.
        fn hear(&mut self, actions: Vec<Action>) {
            for action in actions {
                let Action::Emit(event) = action else {
                    continue;
                };
                if let IrcxEvent::CallUpdated { call } = *event {
                    let cue = self.sounds.changed(&call, self.now);
                    let order = self.sounds.order(cue, self.now, self.minute, &self.store);
                    self.cues.extend(order.cue);
                }
            }
        }

        fn repeats(&self) -> Option<Tone> {
            self.sounds
                .order(None, self.now, self.minute, &self.store)
                .repeat
        }

        fn cues(&mut self) -> Vec<Tone> {
            std::mem::take(&mut self.cues)
        }

        fn rung(&mut self, session: &mut SessionState, nick: &str, id: &str) {
            self.hear(session.on_line(&from(nick, &format!("ring {id} 2 audio"))));
        }

        /// A call rung out, and its id.
        fn ring(&mut self, session: &mut SessionState, nick: &str) -> String {
            let (call, actions) = session.start_call(nick, false);
            self.hear(actions);
            call.unwrap().id
        }

        /// A call from `nick`, answered and connected.
        fn talk(&mut self, session: &mut SessionState, nick: &str, id: &str) {
            self.rung(session, nick, id);
            self.hear(session.accept_call(id, false).1);
            self.hear(session.call_connected(id));
            self.cues.clear();
        }
    }

    #[test]
    fn the_caller_hears_it_ring_until_it_is_answered() {
        let (mut room, mut me) = (Room::new(), session());
        let id = room.ring(&mut me, "sable");
        assert_eq!(room.repeats(), Some(Tone::Ringback));
        room.hear(me.on_line(&from("sable", &format!("ringing {id}"))));
        assert_eq!(room.repeats(), Some(Tone::Ringback));
        room.hear(me.on_line(&from("sable", &format!("accept {id} {HANDSHAKE}"))));
        assert_eq!(room.repeats(), None);
        room.hear(me.call_connected(&id));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Joined]));
        room.hear(me.on_line(&from("sable", &format!("hangup {id}"))));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Ended]));
    }

    #[test]
    fn a_call_out_that_comes_to_nothing_ends_with_the_tone() {
        type End = fn(&mut SessionState, &str) -> Vec<Action>;
        let ends: [End; 6] = [
            |me, id| me.hang_up(id),
            |me, id| me.on_line(&from("sable", &format!("decline {id}"))),
            |me, _| me.expire_calls(Instant::now() + Duration::from_secs(31)),
            |me, _| me.on_line(":sable!u@host QUIT :bye"),
            |me, _| me.on_disconnected("the connection ended"),
            |me, id| {
                me.on_line(&from("sable", &format!("accept {id} {HANDSHAKE}")));
                me.call_failed(id, None)
            },
        ];
        for (n, end) in ends.into_iter().enumerate() {
            let (mut room, mut me) = (Room::new(), session());
            let id = room.ring(&mut me, "sable");
            room.hear(end(&mut me, &id));
            assert_eq!(
                (room.repeats(), room.cues()),
                (None, vec![Tone::Ended]),
                "end {n}"
            );
        }
    }

    /// However a ring stops, it stops, and says no more about it.
    #[test]
    fn a_ring_nobody_answered_here_only_stops() {
        type End = fn(&mut SessionState) -> Vec<Action>;
        let ends: [End; 8] = [
            |me| me.decline_call("abc"),
            |me| me.on_line(&from("sable", "hangup abc")),
            |me| me.expire_calls(Instant::now() + Duration::from_secs(46)),
            |me| me.on_line(":sable!u@host QUIT :bye"),
            |me| me.on_disconnected("the connection ended"),
            |me| me.end_calls(),
            // Taken, or turned down, on another of this person's clients.
            |me| {
                let line = format!("accept abc {HANDSHAKE}");
                me.on_line(&from("me", &line).replace("TAGMSG me", "TAGMSG sable"))
            },
            |me| me.on_line(&from("me", "decline abc").replace("TAGMSG me", "TAGMSG sable")),
        ];
        for (n, end) in ends.into_iter().enumerate() {
            let (mut room, mut me) = (Room::new(), session());
            room.rung(&mut me, "sable", "abc");
            assert_eq!(room.repeats(), Some(Tone::Ringtone), "end {n}");
            room.hear(end(&mut me));
            assert_eq!((room.repeats(), room.cues()), (None, vec![]), "end {n}");
        }
    }

    #[test]
    fn answering_stops_the_ring_and_ending_has_its_tone() {
        let (mut room, mut me) = (Room::new(), session());
        room.rung(&mut me, "sable", "abc");
        // The same ring again, or a change that is not a new state.
        room.rung(&mut me, "sable", "abc");
        room.hear(me.set_call_muted("abc", true));
        assert_eq!(room.repeats(), Some(Tone::Ringtone));
        room.hear(me.accept_call("abc", false).1);
        assert_eq!(room.repeats(), None);
        room.hear(me.call_connected("abc"));
        room.hear(me.set_call_muted("abc", false));
        assert_eq!(
            (room.repeats(), room.cues()),
            (None, vec![Tone::Joined, Tone::Unmuted])
        );
        room.hear(me.hang_up("abc"));
        assert_eq!(room.cues(), [Tone::Ended]);
        // A late word about it is about nothing.
        room.hear(me.call_closed("abc"));
        assert_eq!((room.repeats(), room.cues()), (None, vec![]));
    }

    #[test]
    fn muting_and_unmuting_are_heard_once_each() {
        let (mut room, mut me) = (Room::new(), session());
        room.talk(&mut me, "sable", "abc");
        room.hear(me.set_call_muted("abc", true));
        room.hear(me.set_call_muted("abc", true));
        assert_eq!(room.cues(), [Tone::Muted]);
        room.hear(me.set_call_muted("abc", false));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Unmuted]));
        room.hear(me.hold_call("abc", true));
        room.cues();
        room.hear(me.set_call_muted("abc", true));
        assert_eq!(room.cues(), []);
    }

    fn voice_room(joined: bool, people: &[&str]) -> VoiceRoom {
        VoiceRoom {
            network: "ergo".into(),
            channel: "#dev".into(),
            people: people
                .iter()
                .map(|nick| ircx_ipc::RoomPerson {
                    nick: (*nick).into(),
                    link: ircx_ipc::RoomLink::Connected,
                    speaking: false,
                    video: None,
                    trust: None,
                    code: None,
                    guest: false,
                })
                .collect(),
            joined,
            server: None,
            muted: false,
            deafened: false,
            camera: false,
        }
    }

    #[test]
    fn a_voice_room_is_heard_coming_and_going() {
        let mut sounds = Sounds::default();
        let key = || "ergo #dev".to_string();
        assert_eq!(
            sounds.room_changed(key(), Some(voice_room(false, &["ann"]))),
            None
        );
        assert_eq!(
            sounds.room_changed(key(), Some(voice_room(true, &["ann"]))),
            Some(Tone::Joined)
        );
        let mut talking = voice_room(true, &["ann"]);
        talking.people[0].speaking = true;
        assert_eq!(sounds.room_changed(key(), Some(talking)), None);
        assert_eq!(
            sounds.room_changed(key(), Some(voice_room(true, &["ann", "bob"]))),
            Some(Tone::Arrived)
        );
        assert_eq!(
            sounds.room_changed(key(), Some(voice_room(true, &["bob"]))),
            Some(Tone::Departed)
        );

        let muted = VoiceRoom {
            muted: true,
            ..voice_room(true, &["bob"])
        };
        assert_eq!(
            sounds.room_changed(key(), Some(muted.clone())),
            Some(Tone::Muted)
        );
        let deafened = VoiceRoom {
            deafened: true,
            ..muted.clone()
        };
        assert_eq!(
            sounds.room_changed(key(), Some(deafened)),
            Some(Tone::Muted)
        );
        assert_eq!(sounds.room_changed(key(), Some(muted)), Some(Tone::Unmuted));

        assert_eq!(
            sounds.room_changed(key(), Some(voice_room(false, &["bob"]))),
            Some(Tone::Ended)
        );
        assert_eq!(sounds.room_changed(key(), None), None);
    }

    #[test]
    fn either_side_holding_is_heard_and_the_one_held_is_kept_company() {
        let (mut room, mut me) = (Room::new(), session());
        room.talk(&mut me, "sable", "abc");
        room.hear(me.hold_call("abc", true));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Held]));
        room.hear(me.hold_call("abc", false));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Resumed]));

        room.hear(me.call_peer_held("abc", true));
        assert_eq!(
            (room.repeats(), room.cues()),
            (Some(Tone::WaitingOnHold), vec![Tone::Held])
        );
        // Said twice, it is heard once.
        room.hear(me.call_peer_held("abc", true));
        assert_eq!(room.cues(), []);
        // With both holding, this side is not waiting for anybody.
        room.hear(me.hold_call("abc", true));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Held]));
        room.hear(me.hold_call("abc", false));
        assert_eq!(room.repeats(), Some(Tone::WaitingOnHold));
        room.cues();
        room.hear(me.call_peer_held("abc", false));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Resumed]));

        room.hear(me.call_peer_held("abc", true));
        room.cues();
        room.hear(me.on_line(&from("sable", "hangup abc")));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Ended]));
    }

    #[test]
    fn a_second_call_rings_quietly_even_on_another_network() {
        let (mut room, mut me) = (Room::new(), session());
        room.talk(&mut me, "sable", "abc");
        let mut elsewhere = session();
        elsewhere.config.network = "other".into();
        room.rung(&mut elsewhere, "cinder", "abc");
        assert_eq!(room.repeats(), Some(Tone::CallWaiting));
        // The first ends: what is left is a phone ringing.
        room.hear(me.hang_up("abc"));
        assert_eq!(
            (room.repeats(), room.cues()),
            (Some(Tone::Ringtone), vec![Tone::Ended])
        );
        room.hear(elsewhere.decline_call("abc"));
        assert_eq!(room.repeats(), None);
    }

    #[test]
    fn two_rings_are_one_sound_until_both_are_over() {
        let (mut room, mut me) = (Room::new(), session());
        room.rung(&mut me, "sable", "abc");
        room.rung(&mut me, "cinder", "def");
        room.hear(me.decline_call("abc"));
        assert_eq!(room.repeats(), Some(Tone::Ringtone));
        room.hear(me.decline_call("def"));
        assert_eq!(room.repeats(), None);
    }

    #[test]
    fn calling_a_second_person_holds_the_first_and_then_rings() {
        let (mut room, mut me) = (Room::new(), session());
        room.talk(&mut me, "sable", "abc");
        room.ring(&mut me, "cinder");
        assert_eq!(
            (room.repeats(), room.cues()),
            (Some(Tone::Ringback), vec![Tone::Held])
        );
        // Back to the first while the second still rings.
        room.hear(me.hold_call("abc", false));
        assert_eq!((room.repeats(), room.cues()), (None, vec![Tone::Resumed]));
    }

    #[test]
    fn somebody_ignored_never_rings() {
        let (mut room, mut me) = (Room::new(), session());
        me.set_ignored(vec!["sable".into()]);
        room.rung(&mut me, "sable", "abc");
        assert_eq!(room.repeats(), None);

        // Nor goes on ringing once ignored, from Settings or the composer.
        for from_settings in [true, false] {
            let (mut room, mut me) = (Room::new(), session());
            room.rung(&mut me, "sable", "abc");
            assert_eq!(room.repeats(), Some(Tone::Ringtone));
            room.hear(match from_settings {
                true => me.set_ignored(vec!["Sable".into()]),
                false => {
                    me.dispatch("sable", "/ignore sable", None);
                    me.drain()
                }
            });
            assert_eq!((room.repeats(), room.cues()), (None, vec![]));
        }
    }

    #[test]
    fn what_keeps_a_notification_quiet_keeps_a_ring_quiet() {
        let (mut room, mut me) = (Room::new(), session());
        room.rung(&mut me, "sable", "abc");
        assert_eq!(room.repeats(), Some(Tone::Ringtone));

        room.store.set_muted("ergo", Some("Sable"), true).unwrap();
        assert_eq!(room.repeats(), None);
        room.store.set_muted("ergo", Some("Sable"), false).unwrap();
        room.store.set_muted("ergo", None, true).unwrap();
        assert_eq!(room.repeats(), None);
        room.store.set_muted("ergo", None, false).unwrap();
        room.store.set_hushed_nicks(&["SABLE".into()]).unwrap();
        assert_eq!(room.repeats(), None);
        room.store.set_hushed_nicks(&[]).unwrap();
        assert_eq!(room.repeats(), Some(Tone::Ringtone));

        room.sounds.rules.silenced = vec![QuietConversation {
            network: "ergo".into(),
            target: "sable".into(),
        }];
        assert_eq!(room.repeats(), None);
        room.sounds.rules = RingRules {
            quiet_hours: Some(QuietHours {
                start: "22:00".into(),
                end: "07:30".into(),
            }),
            silenced: Vec::new(),
        };
        assert_eq!(room.repeats(), Some(Tone::Ringtone));
        room.minute = 23 * 60;
        assert_eq!(room.repeats(), None);

        // Being quiet is about who calls, not about calls one makes or is in.
        room.hear(me.accept_call("abc", false).1);
        room.hear(me.call_connected("abc"));
        room.hear(me.hang_up("abc"));
        assert_eq!(room.cues(), [Tone::Joined, Tone::Ended]);
        room.ring(&mut me, "sable");
        assert_eq!(room.repeats(), Some(Tone::Ringback));
    }

    #[test]
    fn quiet_hours_are_read_as_the_window_reads_them() {
        assert!(is_quiet("09:00", "17:00", 9 * 60));
        assert!(!is_quiet("09:00", "17:00", 17 * 60));
        assert!(is_quiet("22:00", "07:00", 6 * 60 + 59));
        assert!(!is_quiet("22:00", "07:00", 7 * 60));
        assert!(!is_quiet("08:00", "08:00", 8 * 60));
        assert!(!is_quiet("late", "07:00", 60));
        assert!(!is_quiet("22:00", "24:00", 23 * 60));
    }

    #[test]
    fn switched_off_nothing_is_heard() {
        let (mut room, mut me) = (Room::new(), session());
        room.rung(&mut me, "sable", "abc");
        let settings = CallSettings {
            sounds: false,
            output: Some("headset".into()),
            ..CallSettings::default()
        };
        room.store.save_call_settings(&settings).unwrap();
        // Mid-ring too.
        assert_eq!(room.repeats(), None);
        room.hear(me.accept_call("abc", false).1);
        room.hear(me.hang_up("abc"));
        assert_eq!(room.cues(), []);

        let settings = CallSettings {
            sounds: true,
            ..settings
        };
        room.store.save_call_settings(&settings).unwrap();
        let order = room
            .sounds
            .order(Some(Tone::Ended), room.now, NOON, &room.store);
        assert_eq!(order.output.as_deref(), Some("headset"));
        assert_eq!(order.cue, Some(Tone::Ended));
    }

    /// A session that died cannot say its call is over.
    #[test]
    fn a_ring_nobody_ends_stops_by_itself() {
        let (mut room, mut me) = (Room::new(), session());
        assert_eq!(room.sounds.runs_out(), None);
        room.rung(&mut me, "sable", "abc");
        assert_eq!(room.sounds.runs_out(), Some(room.now + RINGS_FOR));
        room.now += RINGS_FOR;
        assert_eq!(room.repeats(), None);
        // And is not in the way of the next.
        room.ring(&mut session(), "cinder");
        assert_eq!(room.repeats(), Some(Tone::Ringback));
    }
}

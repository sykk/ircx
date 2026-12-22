//! Channel voice rooms as metadata describes them: which channels have one and
//! who is in each.

use ircx_ipc::{IrcxEvent, RoomLink, RoomPerson, VoiceRoom};

use crate::call::{ROOM_KEY, VOICE_KEY};
use crate::session::SessionState;

impl SessionState {
    pub fn voice_rooms(&self) -> Vec<VoiceRoom> {
        let mut rooms: Vec<VoiceRoom> = self
            .channels
            .keys()
            .filter_map(|key| self.voice_room(key))
            .collect();
        rooms.sort_by(|a, b| a.channel.cmp(&b.channel));
        rooms
    }

    fn voice_room(&self, key: &str) -> Option<VoiceRoom> {
        let channel = self.channels.get(key)?;
        if !channel.joined || self.metadata(&channel.name, VOICE_KEY).is_none() {
            return None;
        }
        let mut people: Vec<RoomPerson> = channel
            .members
            .values()
            .filter(|member| !self.is_me(&member.nick))
            .filter(|member| {
                self.metadata(&member.nick, ROOM_KEY)
                    .is_some_and(|room| self.isupport.casemapping.equal(room, &channel.name))
            })
            .map(|member| RoomPerson {
                nick: member.nick.clone(),
                link: RoomLink::None,
                speaking: false,
            })
            .collect();
        people.sort_by_key(|person| self.fold(&person.nick));
        Some(VoiceRoom {
            network: self.config.network.clone(),
            channel: channel.name.clone(),
            people,
            joined: false,
            muted: false,
            deafened: false,
        })
    }

    /// Emits every room that changed since the window was last told.
    pub(crate) fn refresh_voice_rooms(&mut self) {
        let any = self
            .metadata
            .values()
            .any(|values| values.contains_key(VOICE_KEY));
        if !any && self.rooms_shown.is_empty() {
            return;
        }
        let keys: Vec<String> = self
            .channels
            .keys()
            .chain(self.rooms_shown.keys())
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for key in keys {
            let now = self.voice_room(&key);
            if self.rooms_shown.get(&key) == now.as_ref() {
                continue;
            }
            let channel = match (&now, self.rooms_shown.get(&key), self.channels.get(&key)) {
                (Some(room), _, _) => room.channel.clone(),
                (None, Some(was), _) => was.channel.clone(),
                (None, None, Some(channel)) => channel.name.clone(),
                (None, None, None) => continue,
            };
            match &now {
                Some(room) => self.rooms_shown.insert(key, room.clone()),
                None => self.rooms_shown.remove(&key),
            };
            self.emit(IrcxEvent::VoiceRoomUpdated {
                network: self.config.network.clone(),
                channel,
                room: now.map(Box::new),
            });
        }
    }

    /// Gives a channel a voice room, or takes it away. Only ops may.
    pub fn set_channel_voice(&mut self, channel: &str, on: bool) -> Result<(), String> {
        if !self.metadata_enabled() {
            return Err(format!(
                "{} does not support voice rooms, which need draft/metadata-2",
                self.network_name()
            ));
        }
        match on {
            true => self.send_command("METADATA", &[channel, "SET", VOICE_KEY, "1"]),
            false => self.send_command("METADATA", &[channel, "SET", VOICE_KEY]),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use ircx_ipc::IrcxEvent;

    use super::*;
    use crate::calls::tests::session;
    use crate::Action;

    fn with_rooms() -> SessionState {
        let mut session = session();
        session.caps.record_available("draft/metadata-2");
        session.caps.ack("draft/metadata-2");
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(":ergo.test 353 me = #dev :@me Ann bob");
        session.on_line(":ergo.test 366 me #dev :End of NAMES list");
        session
    }

    fn rooms_said(actions: &[Action]) -> Vec<(String, Option<Vec<String>>)> {
        actions
            .iter()
            .filter_map(|action| match action {
                Action::Emit(event) => match event.as_ref() {
                    IrcxEvent::VoiceRoomUpdated { channel, room, .. } => Some((
                        channel.clone(),
                        room.as_ref()
                            .map(|room| room.people.iter().map(|p| p.nick.clone()).collect()),
                    )),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_channel_without_the_key_has_no_room() {
        let mut session = with_rooms();
        session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        assert!(session.voice_rooms().is_empty());
    }

    #[test]
    fn an_opted_in_channel_lists_who_is_in_its_room() {
        let mut session = with_rooms();
        let actions = session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), Some(vec![]))]);
        let actions = session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #DEV"));
        assert_eq!(
            rooms_said(&actions),
            vec![("#dev".into(), Some(vec!["Ann".into()]))]
        );
        let actions = session.on_line(&format!(":ergo.test 761 * bob {ROOM_KEY} * #elsewhere"));
        assert!(rooms_said(&actions).is_empty());
        assert_eq!(session.voice_rooms()[0].people.len(), 1);
    }

    #[test]
    fn the_join_batch_before_names_still_fills_the_room() {
        let mut session = session();
        session.caps.record_available("draft/metadata-2");
        session.caps.ack("draft/metadata-2");
        session.on_line(":me!u@h JOIN #dev");
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        let mut actions = session.on_line(":ergo.test 353 me = #dev :me Ann");
        actions.extend(session.on_line(":ergo.test 366 me #dev :End"));
        assert_eq!(
            rooms_said(&actions).last(),
            Some(&("#dev".into(), Some(vec!["Ann".into()])))
        );
    }

    #[test]
    fn leaving_and_losing_the_key_take_the_room_away() {
        let mut session = with_rooms();
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        session.on_line(&format!(":ergo.test 761 * Ann {ROOM_KEY} * #dev"));
        let actions = session.on_line(":Ann!u@h QUIT :bye");
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), Some(vec![]))]);
        let actions = session.on_line(&format!(":ergo.test 766 * #dev {VOICE_KEY} :Key deleted"));
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), None)]);
    }

    #[test]
    fn a_disconnect_takes_every_room_away() {
        let mut session = with_rooms();
        session.on_line(&format!(":ergo.test 761 * #dev {VOICE_KEY} * 1"));
        let actions = session.on_disconnected("gone");
        assert_eq!(rooms_said(&actions), vec![("#dev".into(), None)]);
    }

    #[test]
    fn an_op_opts_a_channel_in_and_out() {
        let mut session = with_rooms();
        session.drain();
        session.set_channel_voice("#dev", true).unwrap();
        session.set_channel_voice("#dev", false).unwrap();
        let lines: Vec<String> = session
            .drain()
            .into_iter()
            .filter_map(|action| match action {
                Action::Send { line, .. } => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(
            lines,
            vec![
                format!("METADATA #dev SET {VOICE_KEY} 1"),
                format!("METADATA #dev SET {VOICE_KEY}"),
            ]
        );
    }

    #[test]
    fn without_metadata_a_channel_cannot_get_a_room() {
        let mut session = session();
        assert!(session.set_channel_voice("#dev", true).is_err());
    }
}

# Ignore, mute and redaction

Moved unedited from `AGENTS.md`; only the headings are new.

Muting silences a conversation and ignoring silences a person, and a channel is
not the person in it who will not stop. An ignore takes effect at the door:
`append` in `crates/ircx-core/src/message.rs` drops the line before it becomes a
`ChatMessage` event, so there is no row, no unread, no notification and no
archive record. **The hole in the archive is not arranged — it falls out.**
Writing is driven off `MessagesAppended` in the event pump, so a line nothing
emits is a line nothing writes down, and the bargain that comes with it is the one irssi and weechat
make: un-ignoring restores nothing, and what was said meanwhile is gone rather
than hidden. Keeping it would mean persisting without emitting, which splits an
invariant that currently holds.

One predicate answers for speech and for the noise of coming and going alike,
because `chat_message` puts the actor in `sender` for a join as much as for a
sentence. `handle_privmsg` returns before it as well, so an ignored line opens
no query, marks nobody online and draws no CTCP reply out of us — an ignore that
replies is not one. What it leaves is as much of the design: kicks, modes and
topics still draw, because those change the channel rather than say something
and somebody kicked by a person they ignore still needs to see why; and the
roster keeps them, because hiding somebody from the member list would be a lie
about who can read what the reader types. A person is named by nick, folded by
the network's casemapping, and the set follows them through a rename for the
reason `move_muted` follows a renamed query — an ignore a rename escapes is an
ignore that stops working. Not a hostmask pattern: a pattern language is a thing
to explain and get wrong, and the question being asked is "I do not want to hear
from this person".

A redaction is the other half of that bargain and runs the opposite way.
`draft/message-redaction` names a message that has already arrived, already
drawn and already been written down, so honouring one means reaching back —
which is the thing an ignore never has to do. The archive does not delete the
row. `redact_message` blanks the text in place, and because `messages_fts` and
`messages_substr` both carry `AFTER UPDATE` triggers, the words leave the two
search indexes with nothing further written; what stays is `redacted_by` and
the fact that a line was there. Deleting the row would take that fact with it,
and a conversation that silently changes shape underneath a reply is one the
reader cannot account for — the specification asks for the opposite, a message
that may go and a deletion that should not be invisible.

Nothing decides locally whether a redaction is allowed. An operator may take
away somebody else's line and a window may have closed on your own; both are
the server's ruling and both come back as a `FAIL REDACT` that already draws.
So `/redact` sends and reads the refusal rather than guessing the rules, which
is the same reason `register_account` stopped holding one network's answers.
`MessageRedacted` is a delta naming a `msgid`, the shape a reaction has, for
the reason a reaction has it: the id may name a message this session never
held, and the window and the archive each apply it to what they have. It shares
a lane with nothing — folded into the message lane it would merge with the
message it is about and deliver the words it exists to take away.

`/ignore` and `/unignore` move the session's own set first and tell the store
afterwards, so the very next line is already gone; a bare `/ignore` lists who is
ignored, in the server tab, while the confirmation lands in the conversation it
was typed in — otherwise the whole of what an ignore looks like is somebody
going quiet. The member menu and the user inspector offer the same, and the
inspector says so when there is one, because a reader who is not told is looking
at somebody whose messages are missing for no reason the window gives. The
settings window lists them beside the mutes, which is where the difference
between the two is worth stating and where an ignore made on a network nobody is
connected to can still be undone.

## Checked against a real server

The same argument reaches registration and redaction, and for the same
reason: both were written against a script this project also wrote, so passing
it proves the two halves agree rather than that either is right.
`ircx-tests/crates/ircx-core-tests/tests/registration_ergo.rs` registers an account against a
real ergo, signs in with it, says something and withdraws it, and then reads
the archive back — the row blanked, the words out of the search index.
`ircx-tests/scripts/registration-rig.sh` stands the server up, because neither capability
is on in a stock one: registration needs `accounts.registration.enabled`, and
ergo does not advertise `draft/message-redaction` at all until
`history.retention.allow-individual-delete` is. A run against a server without
them measures the client declining to act, which is a different test.

What that probe does not reach is the verification code, which arrives by
email. The capability ergo advertises here is `before-connect` alone, so a
registration with `*` for an address is answered `SUCCESS` outright, and
`REGISTER VERIFICATION_REQUIRED` stays where the scripted tests and
`docs/manual-verification.md` have it.

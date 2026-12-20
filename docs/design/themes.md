# Themes: one system, two kinds

**Status: proposed, 2026-12-20.** Nothing here is built yet. Where this note
disagrees with `timeline.md` or `src/lib/theme`, the code is still what ships;
this is the decision the next theme work is held to. The mockups it was settled
against are boards B, E, F, I and J of the [rework
canvas](https://claude.ai/artifact/TgVoUBhJ5rEc9wHPxuafKE).

## The rule

**A theme changes how ircx looks. It never changes what the window is made of.**
The title bar, the sidebar, the channel header, the member list, the composer
and the status bar are in every theme, in the same places, doing the same
things. A theme can colour them, set their type, put brackets round what they
already say and draw a rule under them. It cannot hide one, move one, or add a
control to one.

That is the line the WeeChat and irssi galleries tempted us across. Board F, the
irssi-shaped one, had no sidebar and no member list, and it was the favourite.
Board I is the same theme inside the ircx window, and it is what we are building:
what people liked about F was how the conversation read, not the absence of a
sidebar. A theme that removes the sidebar is a different client, and every
feature that lives in the sidebar would have to answer for it.

## One system, two kinds

Every theme is the same three files it is today: `theme.json`, `theme.css` with
the token values, and an optional `ui.css`. What is new is one field in the
manifest:

```json
{
  "name": "Bracket",
  "author": "ircx",
  "version": "1.0.0",
  "appearance": "dark",
  "kind": "classic"
}
```

`kind` says how the conversation is written out:

- **`modern`**: messages gather into runs under one header, with a spine,
  density, a bounded line length, and cards for pastes, reactions and previews.
  This is the timeline that ships today. Reading room (board B) is its default
  theme.
- **`classic`**: one line per event, written from format strings, the way irssi
  and WeeChat themes work. Bracket (board F) is the first of these.

A manifest without `kind` is `modern`, so every theme on disk keeps working.

### Why not two systems

Two systems was the first idea, and it would have meant two token contracts,
two editors, two loaders and two sets of tests. Worse, the window itself would
then belong to both. A new status-bar item would have to be themed twice and
would ship half-themed whenever one side was forgotten.

Everything outside the timeline is the same in both kinds: surfaces, text,
accent, connection states, the nick palette, the faces, and the chrome that the
rule above holds fixed. Only the conversation differs. So the kind chooses a
renderer for the timeline and nothing else. The token contract, `REQUIRED_TOKENS`,
the editor, `ui.css` and its sanitiser are shared, and a classic theme is a
modern theme's whole contract plus its own output rules.

## A theme may now set the timeline

`timeline.md` records that widening `theme.json` was refused. A theme was a set
of token values, and layout was the reader's. This note reverses that, for a
reason that note already gives: _a look is more than a palette_. `presets.ts`
exists because Classic IRC needed black surfaces _and_ no spine _and_ `<nick>`,
and a palette could not say so. Presets work for the looks we ship. They do not
work for a theme somebody writes and shares, because a preset is code in this
repository. Moving the bundle into the theme file is what lets a theme from
outside carry its own look.

What a theme says about the timeline is a **default, not a mode**, which is the
promise presets already make:

1. **The reader's explicit choice wins.** Once somebody turns the spine on, the
   spine is on in every theme until they change it again.
2. **The theme's value comes next.**
3. **The app's default comes last.**

This needs one change in how settings are stored. `ircx.presentation` holds a
whole `Presentation` today, so a value the reader set cannot be told apart from
one they never touched. It becomes sparse: only the keys the reader changed.
A "Use the theme's layout" control clears them.

Some settings stay the reader's alone. No theme can set them:

- **Window scale and message size.** These are accessibility settings, chosen for
  someone's eyes.
- **Nick colours on or off, and mIRC formatting on or off.** Both decide whether
  information other people sent is drawn, not how it looks.
- **The faces the reader picked.** A theme may name faces from the list in
  `typography.ts`. A face the reader chose still paints after it, for the reason
  `timeline.md` gives.

Presets dissolve. Each one's `presentation` and `faces` move into its theme's
`theme.json`, and the theme picker becomes the only place a look is chosen.

## The modern kind

Its `timeline` section is the existing `Presentation` fields, minus the ones
listed above:

```json
"timeline": { "spine": true, "clock": "24h", "clockSide": "right",
              "nickBrackets": false, "align": "center",
              "measure": "theme", "compactSingletons": false }
```

Nothing about how the modern timeline renders changes in this work. Reading room
is a palette and type pass on `ircx-dark`: board B. It becomes the default theme
and `FALLBACK_THEME_ID`, so it is also what `global.css` imports statically.

## The classic kind

A classic timeline draws one line per event, with no runs, no spine and no cards.
The time is on every line. Grouping is still computed, because search and replies
use it, but a classic theme does not draw it.

### Line formats

`theme.json` carries a `classic` section with one format per kind of event:

```json
"classic": {
  "nick": "inline",
  "wrap": "hang-text",
  "marker": "rule",
  "formats": {
    "message": "{time} <{mode}{nick}> {text}",
    "action":  "{time}  {event: *} {nick} {text}",
    "notice":  "{time} -{nick}- {text}",
    "join":    "{time} {prefix:-!-} {nick} [{userhost}] has joined {channel}",
    "part":    "{time} {prefix:-!-} {nick} [{userhost}] has left {channel} [{reason}]",
    "quit":    "{time} {prefix:-!-} {nick} [{userhost}] has quit [{reason}]",
    "nick":    "{time} {prefix:-!-} {nick} is now known as {newnick}",
    "topic":   "{time} {prefix:-!-} {nick} changed the topic of {channel} to: {text}",
    "mode":    "{time} {prefix:-!-} mode/{channel} [{modes}] by {nick}",
    "kick":    "{time} {prefix:-!-} {target} was kicked from {channel} by {nick} [{reason}]",
    "day":     "--- Day changed {date}"
  }
}
```

The grammar is deliberately small:

- **Literal text** is drawn as written.
- **`{field}`** is one of a closed list: `time`, `date`, `nick`, `mode`,
  `userhost`, `channel`, `text`, `reason`, `newnick`, `target`, `modes`. Each
  field is drawn in its own role, so `{nick}` takes the nick colour and
  `{userhost}` takes the host colour, with no styling written in the format.
- **`{role:literal}`** draws a literal in a role from a closed list: `prefix`,
  `event`, `dim`, `bracket`. That is how `-!-` gets its blue.

Every role resolves to a token in `theme.css`: `--classic-prefix`,
`--classic-host`, `--classic-dim` and so on. So the format chooses _what_ is
written and the tokens choose _what colour_, which keeps one rule true:
**a colour only ever comes from a token**. A format cannot carry a colour, a
class, markup or a URL. It is text and field names, and `parse.ts` refuses
anything else by name, the way it refuses a bad token today. A missing format
falls back to the built-in one for that event, so a theme only writes the lines
it wants to change.

Formats cover only events the timeline already draws. A new event kind gets a
built-in format first and becomes themeable second, so a theme never decides
whether something is shown.

### Layout

- **`nick`** is either `inline`, so the nick sits in the line as Bracket and
  Paperlog do, or `{ "column": 12, "separator": "│" }`, so the nick is
  right-aligned in a fixed column behind an optional rule, as Splitline does.
  The column is fixed and truncates, for the reason the rail column does today:
  a width that followed the longest name would move the text every time someone
  new spoke.
- **`wrap`** says where a wrapped line continues. `hang-text` lines it up under
  the start of the text. `hang-time` lines it up under the nick. `none` returns
  it to the left edge.
- **`marker`** is the read marker's look: `rule`, `dashes` or `label`.

A classic timeline runs to the full width of the pane. The bounded measure is
one of the modern rules it gives up on purpose: a terminal log with a margin is
not what anyone asking for this look wants.

### The rest of the window

The chrome stays, as the rule requires. Classic themes reach it the same way
modern ones do, through tokens, plus two small text options under `classic`:

- **`prompt`**, a format with one field, `{target}`, drawn in the composer before
  the input: `[{target}]`. Empty by default.
- **`brackets`**, `true` or `false`, wraps each status-bar item in `[ ]`. The
  items, their order and what they say do not change.

The member list keeps its two groups, operators and members. Board I draws them
as `-- ops (2)`, which a theme can do with tokens and `ui.css`. The mode prefixes
get their own tokens, `--member-op` and `--member-voice`, so they can be coloured
the way Splitline colours them.

## What the readability rules still require

A classic timeline is still bound by `readability/READABILITY.md` except where
this note says otherwise:

- **The full nick is always visible.** A column truncates the nick only where the
  full name is one hover or one click away, the same as the rail column today.
  Nick hues stay inside 186–335°.
- **The unread seam still states its counts.** `marker` changes the rule, not
  what it says: `── 9 new · 4 people · 21 min · 1 mention ──`.
- **Previews still load only on request.** A link gets an inline `[preview]`
  control, and the preview opens under the line.
- **Reactions still name people:** `[+1 kip, you]` at the end of the line. A
  reply is a `↳ nick: excerpt` line above the message. Both degrade to plain IRC
  as they do now.
- **Presence digests stay the reader's setting.** In a classic theme a digest is
  one `-!-` line.

Given up on purpose: grouping into runs, the spine, and the bounded measure.
`READABILITY.md` gets a short section saying so.

## Open questions

- **Warm hues outside the nick palette.** Joins in green, quits in red and a
  yellow voice prefix are what the old clients did, and what boards E to I draw.
  The rule that warm hues mean connection and security state was written for
  nick colours. Proposed answer: event and mode roles get their own tokens, and
  the contrast tests check them without the hue rule.
- **Self-messages.** irssi draws your own nick bold and white, WeeChat in its own
  colour. This is probably a `--classic-self` token, but it has not been decided.
- **Editing formats.** The editor (board D) needs a format field with a live
  line under it. Whether people edit formats in the app, or only in a theme
  file, decides how much of that gets built.

## Order of work

1. This note, with the pointers in `timeline.md` and `AGENTS.md`.
2. Sparse presentation storage, and the `kind` and `timeline` manifest fields.
   No visible change on its own.
3. Reading room as the default theme. Presets move into their themes' manifests.
4. The classic renderer, the format grammar and its parser tests. Then Bracket,
   with Splitline's member list, as the first classic theme.
5. Port `ircx-classic` and `ircx-terminal` to `kind: "classic"`, and update
   `timeline.md` and `READABILITY.md` to match what shipped.

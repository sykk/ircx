# Themes: one system, two kinds

Why themes are built the way they are. What a theme file may contain is in
`examples/themes/README.md`; the settings that sit over a theme are in
`settings.md`.

## The rule

**A theme changes how ircx looks. It never changes what the window is made of.**
The title bar, the sidebar, the channel header, the member list, the composer
and the status bar are in every theme, in the same places, doing the same
things. A theme can colour them, set their type, put brackets round what they
already say and draw a rule under them. It cannot hide one, move one, or add a
control to one.

That is the line the WeeChat and irssi galleries tempted us across. The mockup
people liked best had no sidebar and no member list. What they liked about it
was how the conversation read, so Classic IRC is that conversation inside the
ircx window. A theme that removes the sidebar is a different client, and every
feature that lives in the sidebar would have to answer for it.

## One system, two kinds

Every theme is the same three files: `theme.json`, `theme.css` with
the token values, and an optional `ui.css`. One field in the
manifest says which kind it is:

```json
{
  "name": "Classic IRC",
  "author": "ircx",
  "version": "1.0.0",
  "appearance": "dark",
  "kind": "classic"
}
```

`kind` says how the conversation is written out:

- **`modern`**: messages gather into runs under one header, with a spine,
  density, a bounded line length, and cards for pastes, reactions and previews.
  Reading room, the default theme, is one.
- **`classic`**: one line per event, written from format strings, the way irssi
  and WeeChat themes work. Classic IRC is one.

A manifest without `kind` is `modern`, so every theme written before
the field existed keeps working.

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

## A theme may set the timeline

Widening `theme.json` was refused at first. A theme was a set of token values,
and layout was the reader's. That was reversed because a look is more than a
palette: Classic IRC needed black surfaces _and_ no spine _and_ `<nick>`, and a
palette could not say so. Presets bundled those for the looks we shipped, but a
preset was code in this repository, so it did nothing for a theme somebody wrote
and shared. The bundle moved into the theme file, and presets are gone.

What a theme says about the timeline is a **default, not a mode**:

1. **The reader's explicit choice wins.** Once somebody turns the spine on, the
   spine is on in every theme until they change it again.
2. **The theme's value comes next.**
3. **The app's default comes last.**

That is why the reader's settings are stored sparse, only the keys they changed:
in a whole record, a value they set could not be told apart from one they never
touched. *Revert*, under the preview, clears them.

Some settings stay the reader's alone. No theme can set them:

- **Window scale and message size.** These are accessibility settings, chosen for
  someone's eyes.
- **Nick colours on or off, and mIRC formatting on or off.** Both decide whether
  information other people sent is drawn, not how it looks.
- **The faces the reader picked.** A theme may name faces from the list in
  `typography.ts`. A face the reader chose still paints after it, for the reason
  `timeline.md` gives.

## The modern kind

Its `timeline` section is the `Presentation` fields, minus the ones listed above:

```json
"timeline": { "spine": true, "clock": "24h", "clockSide": "right",
              "nickBrackets": false, "align": "center",
              "measure": "theme", "compactSingletons": false }
```

## The classic kind

A classic timeline draws one line per event, with no runs, no spine and no cards.
Grouping is still computed, but a classic theme does not draw it.

### Line formats

`theme.json` carries a `classic` section with one format per kind of event:

```json
"classic": {
  "nick": "inline",
  "wrap": "hang-text",
  "marker": "rule",
  "formats": {
    "message": "{time} <{mode}{nick}> {text}",
    "action":  "{time} {event:*} {nick} {text}",
    "notice":  "{time} -{nick}- {text}",
    "join":    "{time} {prefix:-!-} {nick} [{userhost}] has joined {channel}",
    "part":    "{time} {prefix:-!-} {nick} [{userhost}] has left {channel} [{reason}]",
    "quit":    "{time} {prefix:-!-} {nick} [{userhost}] has quit [{reason}]",
    "nick":    "{time} {prefix:-!-} {nick} is now known as {newnick}",
    "topic":   "{time} {prefix:-!-} {nick} changed the topic of {channel} to: {text}",
    "mode":    "{time} {prefix:-!-} mode/{channel} [{modes}] by {nick}",
    "kick":    "{time} {prefix:-!-} {target} was kicked from {channel} by {nick} [{reason}]",
    "day":     "{prefix:---} Day changed {date}"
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
class, markup or a URL. It is text and field names, and `parseFormat` refuses
anything else by name, the way a bad token is refused. A missing format
falls back to the built-in one for that event, so a theme only writes the lines
it wants to change.

A theme that needs more than a colour per role, such as a filled tag for a
join and a different one for a quit, does it in `ui.css`, not in the format.
Each line carries `data-event` and each role span `data-role`, so the format
stays text while the stylesheet tells the pieces apart. Segments, an example
theme, draws its event tags that way.

Formats cover only events the timeline already draws. A new event kind gets a
built-in format first and becomes themeable second, so a theme never decides
whether something is shown.

### Layout

- **`nick`** is either `inline`, so the nick sits in the line as in Classic IRC,
  or `{ "column": 12, "separator": "│" }`, so the nick is
  right-aligned in a fixed column behind an optional rule, as in the Solarized example. The column is fixed and truncates, for the reason the rail column does:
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

The member list keeps its two groups, operators and members, and a theme can
restyle their headings with tokens and `ui.css`. The mode prefixes have their own
tokens, `--member-op` and `--member-voice`.

The prefix, event and mode roles have tokens of their own so that they can be the
greens, reds and yellows the old clients used. The nick palette's hue range does
not apply to them, because it exists to keep nicknames clear of the colours that
mean connection and security state.

## Readers can write lines too

The line builder on the Appearance page edits the same `classic` section, over
the theme's own and per theme. It needs no format of its own, so a look saved
from it is a theme anybody could have written by hand. `settings.md` has the
details.

## What a classic timeline may not give up

- **The full nick is always visible.** A column truncates the nick only where the
  full name is one hover or one click away, as in the rail
  column. Nick hues in the themes ircx ships stay inside 186–335°.
- **The unread seam still states its counts.** `marker` changes the rule, not
  what it says: `── 9 new · 4 people · 21 min · 1 mention ──`.
- **Previews still load only on request.** A link to an image gets an inline
  `[preview]` control, and the preview opens under the line.
- **Reactions still name people:** `[+1 kip, you]` at the end of the line.
- **A long run of joins and parts still folds.** In a classic theme the digest is
  one line, which opens on a click.

Given up on purpose: grouping into runs, the spine, and the bounded measure.

## Not decided

- **Your own messages.** irssi draws your nick bold and white, WeeChat in a colour
  of its own. ircx draws it as anybody else's. It would probably be a
  `--classic-self` token.

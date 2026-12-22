# Example themes

Each theme is a directory with:

- `theme.json` — name, author, version, and `"appearance": "dark"` or `"light"`
- `theme.css` — CSS custom properties on `:root` (colours, spacing, radii)
- `ui.css` *(optional)* — animations, transitions, and layout tweaks

## theme.json

```json
{
  "name": "Cyberpunk",
  "author": "you",
  "version": "1.0.0",
  "appearance": "dark",
  "kind": "modern",
  "timeline": { "spine": false, "clock": "24h-seconds", "clockSide": "left", "nickBrackets": true },
  "faces": { "prose": "mono", "mono": "courier" }
}
```

`kind` is optional and `"modern"` when left out: messages gather into runs
under one header. `"classic"` writes one line per event from format strings, the
way irssi and WeeChat themes do; see *Classic themes* below.

`timeline` is optional. It sets defaults for the timeline settings on the
**Appearance** page, and any setting the reader has changed there still wins.
It may set `spine`, `spineColors`, `clock`, `clockSide`, `nickBrackets`,
`nickAtRail`, `nickEveryLine`, `align`, `compactSingletons`, `measure` and
`clockEmphasis`. `spineColors` is `"groups"`, where only a conversation's spine
is coloured, or `"speakers"`, where every run takes its speaker's colour.
`messageSize`, `nickColors` and `ircFormatting` are the reader's alone, and a
theme that sets them is refused with a message saying so.

`faces` is optional. `prose` is one of `"inter"`, `"system"`, `"georgia"`,
`"humanist"` or `"mono"` (prose in the mono face), and `mono` is one of
`"jetbrains"`, `"system"`, `"liberation"` or `"courier"`. A face the reader chose
on the **Appearance** page still wins, and the window scale is never a theme's.

Install by copying a folder into ircx's themes directory:

```
%APPDATA%\chat.ircx.app\themes\cyberpunk\    (Windows)
~/.local/share/chat.ircx.app/themes/cyberpunk/   (Linux)
```

Then choose it in **Appearance** (command palette → appearance).

## ui.css

Rules are injected when the theme is active. Scope with `[data-theme="<folder-name>"]`
and target UI regions with `[data-ui="…"]`:

| `data-ui` | Region |
|-----------|--------|
| `shell` | Outer window grid |
| `titlebar` | Custom title bar |
| `sidebar` | Network / channel list |
| `main` | Conversation area |
| `statusbar` | Bottom connection bar |
| `pane` | One split pane |
| `timeline` | Message scroller |
| `composer` | Input area |
| `message-row` | One message line |
| `typing` | Typing indicator |
| `members` | Member list drawer |
| `palette` | Command palette dialog |

`ui.css` cannot use `@import`, `url()`, or script — themes must not fetch remote
resources.

## cyberpunk

Neon accent palette with fade-in messages, a pulsing typing indicator, and a
short palette entrance animation. Copy from `examples/themes/cyberpunk/`.

## solarized

A classic theme after WeeChat on Solarized dark: nicknames right-aligned in a
12-character column behind `│`, `-->` and `<--` for comings and goings, a
dashed unread marker, a `#chan›` prompt, light bars over the dark buffer and a
nicklist set as `operators [2]`. Every line format is its own, in
`theme.json`'s `classic.formats`. Copy from `examples/themes/solarized/`.

## dotline

A classic theme after irssi's syntax theme: quiet greys and one cyan, dim
times, `<@nick>` in grey brackets, and every event led by a trail of dots that
fades in, as `··· (join!#ircx) (mira = mira@ircx/dev)`. Status-bar items are
framed `-- like this --`. The fade is the one thing a format cannot say: its
`ui.css` draws it on `[data-role="prefix"]`. Copy from `examples/themes/dotline/`.

## segments

A classic theme after termi's powerline look: the time, the prompt and each
status-bar item are filled segments ending in an arrow, and every event line
leads with an uppercase tag in the nick column, `JOIN`, `QUIT`, `RENAME`, each
in a colour of its own. Its `ui.css` tells the tags apart with `data-event`
and takes their colours from `--success`, `--warning` and the other tokens.
Copy from `examples/themes/segments/`.

## Classic themes

A theme with `"kind": "classic"` may add a `classic` section. Everything in it is
optional, and a format left out takes the built-in one:

```json
"classic": {
  "nick": "inline",
  "wrap": "hang-text",
  "marker": "rule",
  "formats": {
    "message": "{time} <{mode}{nick}> {text}",
    "join": "{time} {prefix:-!-} {nick} [{userhost}] has joined {channel}"
  }
}
```

- **`formats`** has one string per line ircx writes: `message`, `action`,
  `notice`, `join`, `part`, `quit`, `nick`, `topic`, `mode`, `kick`, `day`, and
  `digest` (the one line a long run of comings and goings folds into). Text is
  drawn as written. `{field}` is one of `time`, `date`, `nick`, `mode`,
  `userhost`, `channel`, `text`, `reason`, `newnick`, `target` and `modes`, and
  only the ones that mean something on that line are accepted. `{role:text}`
  draws `text` in one of the roles `prefix`, `event`, `dim` or `bracket`. Write
  `{{` and `}}` for a brace. An empty field takes the brackets round it with it,
  so `has quit [{reason}]` with no reason reads `has quit`.
- **`nick`** is `"inline"`, or `{ "column": 12, "separator": "│" }` to
  right-align the nick in a fixed column, cut off rather than widened.
- **`wrap`** is where a wrapped line continues: `"hang-text"` under the text,
  `"hang-time"` under the nick, `"none"` at the left edge.
- **`marker`** is how the unread marker is drawn: `"rule"`, `"dashes"` or
  `"label"`. What it says does not change.
- **`prompt`** is drawn in the composer before the input. Its one field is
  `{target}`, the conversation: `"[{target}]"` draws `[#ircx]`. Empty by default.
- **`brackets`**, `true` or `false`, sets each status-bar item in `[ ]`. The
  items and what they say do not change.

Each line carries `data-event` with the line it is (`join`, `quit`,
`message`, `day` and so on), and each `{role:text}` is a span with `data-role`
naming its role, so a `ui.css` can draw a join's `{event:…}` apart from a
quit's. The time is `[data-part="time"]`. The role and field spans set their
colour inline, so a rule that recolours them needs `!important`; Segments
shows the way.

Links on a classic line are written out whole, in `--accent`, with
` [preview]` after an image. There is no card under the line: the image is
fetched only when the reader clicks `[preview]`, appears under the text, and
`[hide]` folds it away again. The `[preview]` is
`[data-ui="link-preview-offer"]` for a `ui.css` that wants it drawn otherwise.
Reactions are written after the text the same way, `[+1 kip, you]`, one bracket
per reaction, in `--classic-dim` or in `--accent` where you are one of them. A
click toggles yours. They are `[data-ui="classic-reaction"]`.

A format carries no colours. Each field and role is drawn in a token, which a
classic theme's `theme.css` must define on top of everything a modern theme
does: `--classic-prefix`, `--classic-event`, `--classic-dim`,
`--classic-bracket`, `--classic-host`, `--classic-channel`, `--member-op` and
`--member-voice` for the `@` and `+` in front of a nick, and `--classic-bar` and
`--classic-bar-text` for a theme that colours its bars. Copy them from
`src/styles/themes/ircx-classic/theme.css`.

Reading room's `ui.css` is the smaller example for a modern theme: it sets the
topic banner as a subtitle and links as underlined text, in both cases by
rebinding the tokens the element is drawn in (`[data-ui="topic-banner"]`,
`[data-link-url]`).

The rest of the window is reached through `ui.css`, as for any theme. Classic
IRC's shows the way: it rebinds tokens inside `[data-ui="topic-banner"]` and
`[data-ui="statusbar"]` rather than naming colours, so everything in the bars
follows, and it sets the member list's headings as `-- operators (2)` through
`[data-ui="member-group-header"]` and `[data-ui="member-count"]`. The `@` and
`+` in the member list are `[data-ui="member-sigil"][data-sigil="@"]`.

## Built-in themes

Two ship with ircx, and both are good starting points to copy:

- **Reading room** (`src/styles/themes/ircx-reading/`): the default. Slate
  surfaces, a soft blue accent, and a prose-first timeline with a spine.
  Every token a theme must define is in its `theme.css`.
- **Classic IRC** (`src/styles/themes/ircx-classic/`): the classic kind, after
  irssi: `08:02 <+kip> on it` and a blue `-!-` in front of every event, in
  mono faces. Its `theme.json` shows `kind`, `classic` and `faces` in use.

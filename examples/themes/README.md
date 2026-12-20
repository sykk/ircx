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

`kind` is optional and `"modern"` when left out. `"classic"` is accepted, but is
drawn as `"modern"` until the classic timeline exists (`docs/design/themes.md`).

`timeline` is optional. It sets defaults for the timeline settings on the
**Appearance** page, and any setting the reader has changed there still wins.
It may set `spine`, `clock`, `clockSide`, `nickBrackets`, `nickAtRail`,
`nickEveryLine`, `align`, `compactSingletons`, `measure` and `clockEmphasis`.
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

## Built-in themes

Two ship with ircx, and both are good starting points to copy:

- **Reading room** (`src/styles/themes/ircx-reading/`): the default. Slate
  surfaces, a soft blue accent, and a prose-first timeline with a spine.
  Every token a theme must define is in its `theme.css`.
- **Classic IRC** (`src/styles/themes/ircx-classic/`): black ground, no spine,
  and the time and `<nick>` in front of every line, set tight, in mono faces.
  Its `theme.json` shows `timeline` and `faces` in use.

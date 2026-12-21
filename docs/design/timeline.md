# How the timeline reads

Moved unedited from `AGENTS.md`; only the headings are new.

## Grouping and the spine

The spine carries grouping, and its hue names the group — taken from whoever
opened it. `src/components/timeline/groups.ts` assigns each message to at most
one, on the evidence of what people typed: a `[topic]` somebody declared, a
leading `nick:` naming somebody in the channel, or a reply, whose tag names the
message answered and so is an address without the guess. Outside a group the
spine is neutral by default; `spineColors: "speakers"`, a presentation setting
a theme may default (Reading room does), gives a run in no group its speaker's
nick colour instead. A group still takes its opener's hue, so a conversation
reads as one colour down the rail, and a mention still takes the accent. An
addressed group is between the two people whose exchange opened it: a third
person answering into it opens their own rather than joining, because admitting
them chained one pair's rule into the next until a group ran down the screen. A
declared topic is a fact its author typed and still takes anybody. A group keeps the spine even
where the run names you; the mention is already marked by the line above the
run and by the tint on its row, and letting it take the spine cost the accent
the second block of every exchange the reader was in.

## Presentation settings

The spine, the clock's format, whether it is set before the spine or on either
side of the nickname, whether the name is stated in front of every line or once
above the run, and the angle
brackets an older client put round it are the reader's, on the settings
window's Appearance page beside the density and in
`src/lib/theme/presentation.ts`. They are settings
rather than tokens, for the density's reason: each of them changes what a
component draws, and a token can only change a value. A theme may still name
them, as defaults in its `theme.json` `timeline` that sit beneath whatever the
reader has set — see *Themes carry their look* below. The name on every line is the
prefix and not the column the head of a run replaced: it sits in the flow of the
prose, where a longer name cannot move the left edge the words start at.
Turning the spine off costs the hue that names a conversation, so a declared
group falls back to the name above its run and an addressed one to the two nick
colours; the gap between two blocks of one group comes back with it, there being
nothing left to span it.

## mIRC formatting

Whether the mIRC codes a message arrives with are drawn is the reader's too, and
`src/lib/ircFormat.ts` is where they are read. This client used to strip them,
on the argument that mIRC's sixteen colours have nowhere to land: the warm hues
mean security state, the nick palette is pinned inside 186-335deg, and a literal
`#FF0000` is colour from outside the token system. That ruled out the palette
rather than the codes. A colour code is an index, and here it resolves to an
expression built from tokens the theme already defines — the extended palette's
own structure gives the hue (`(code - 16) % 12`) and the shade
(`Math.floor((code - 16) / 12)`), the twelve hues land on eight colour tokens
with the gaps filled by mixing the two either side, and the greys run the ramp
from `--surface-base` to `--text-primary`. Nothing in that file emits a literal
colour, which is what keeps the contract `overrides.ts` enforces intact. The
greys make the ramp one of prominence rather than of lightness, so mIRC's black
comes out faint: on a dark theme the honest alternative is text the colour of
the surface behind it, which is a refusal to render rather than a rendering.

Markdown is parsed first, on the raw line, and `applyIrcFormat` walks the tree
afterwards with one cursor — the codes mean nothing to `parseSpans` and reach it
inside ordinary text spans. The state is a machine over the line rather than a
tree, so a colour opened before a `**bold**` is still open after it, and that is
why the walk threads a cursor instead of mapping. A fenced paste keeps its text
and loses its codes: colouring it would be the client editing what somebody
pasted. What still strips everywhere is what quotes a message rather than draws
it — excerpts, search snippets, the presence digests and the system rows, a
topic change among them, those being the client's own summary lines.

The composer sends them as well as draws them, on the chords mIRC bound:
Ctrl+B, Ctrl+I, Ctrl+U, Ctrl+R and Ctrl+O, wrapping a selection when there is
one because the codes come in pairs. They are handled in the composer rather
than in `src/lib/keybindings.ts`, which dispatches actions at the app while
these edit the text in the box the way Ctrl+A selects it. The colour picker
takes Shift with it — Ctrl+K is the command palette, which the title bar
advertises — and its swatches are drawn in the values this theme resolves them
to, a swatch showing mIRC's own being a promise the timeline would not keep.
A control code puts nothing on screen inside a textarea, so a draft carrying one
is previewed above the box; that is the only thing in the composer that says a
line is being formatted at all.

## Faces and scale

The two faces and the window scale are the reader's too, in
`src/lib/theme/typography.ts`. A face is chosen from a list rather than typed,
because `src/lib/theme/overrides.ts` keeps `--font-ui` and `--font-mono` out of
a theme's reach on the argument that an arbitrary value on the root element is a
stylesheet-shaped hole, and a list opens that door only as far as a reader needs
it. A theme may name faces from the same lists, in its `theme.json` `faces`, and
the reader's own choice still wins, so a theme cannot take back a font somebody
chose. The scale is never a theme's. The scale is not a token at all: the app sets its type in px, so a
font-size on the root moves nothing, and a CSS `zoom` would scale boxes without
scaling `window.innerWidth` — it goes to the webview's own zoom, where every
measurement scales together.

## Themes carry their look

A look is more than a palette. Classic IRC needed black surfaces *and* no spine
*and* the time and then `<nick>` at the head of a run, and for a while
`presets.ts` bundled a theme, the timeline settings and the faces into one click.
That worked for the looks this repository ships and for nothing anybody else
wrote, because a preset was code here. So the bundle moved into the theme:
`theme.json` may carry a `timeline` and `faces`, and choosing the theme is
choosing its look (`docs/design/themes.md`, `examples/themes/README.md`).

Two themes ship, one for each look the rework settled on: Reading room, the
default, with the spine and prose faces; and Classic IRC, the classic kind, which
writes one line per event from format strings (`src/lib/theme/classic.ts`,
`src/components/timeline/Classic.tsx`). Everything in this note about runs, the
spine and the head of a run is the modern kind's. Every
other look is a theme somebody installs, and the retired built-in ids are mapped
to the nearer of the two where a stored id is read (`apply.ts`).

What a theme says is a default, never a mode. The reader's settings are kept
sparse — only what they changed, in `ircx.presentation.choices` and
`ircx.typography.choices` — and resolve over the theme's, which resolve over
the app's. Somebody who turned the spine on has it on in every theme until they
change it again. The bar under the preview counts what differs from the theme
as it shipped, and *Revert* drops it.

*Save as new theme…* writes that look out as a theme folder of the reader's own
(`saveAs.ts`): the theme's files with the token edits, density, layout and faces
folded in, and its `ui.css` rescoped to the new id. Those settings are then
cleared, since they would otherwise go on covering every other theme and the
original would never look like itself again. They are cleared only once the new
theme has been read back from disk.

Some things a theme can never set, and `parse.ts` refuses a theme that tries by
name: the message size and the window scale, which are accessibility settings
somebody chose for their eyes, and the nick colours and mIRC formatting, which
decide whether what other people sent is drawn at all. Dropping the reader's
settings for a theme's look keeps these four, because clearing them would hand
them to the app's defaults rather than to the theme.

## The grouping grade that was taken out

`readability/READABILITY.md` records a third grouping grade, guessed from timing
and participants. **It shipped and was taken out again**, and the reason is the
useful part: grouping separates conversations happening at once, so a channel
where everybody is in the same conversation has nothing to separate. A live run
returned twenty messages between three people as one group spanning the lot. No
threshold fixes it — a shorter gap only chops one conversation into arbitrary
pieces. A guess worth drawing fires only where it separates two disjoint sets of
people in one window, which is clustering rather than a timer.

## Panes

Every pane on a channel draws its own member list inside it. A split carries a
ratio and its divider moves by pointer or arrow key. The layout tree survives a
restart, written down as the conversations its panes hold; one whose
conversation is gone takes its pane with it.

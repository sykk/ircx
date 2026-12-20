# How the timeline reads

Moved unedited from `AGENTS.md`; only the headings are new.

## Grouping and the spine

The spine carries grouping, and its hue names the group — taken from whoever
opened it. `src/components/timeline/groups.ts` assigns each message to at most
one, on the evidence of what people typed: a `[topic]` somebody declared, or a
leading `nick:` naming somebody in the channel. An addressed group is between
the two people whose exchange opened it: a third person answering into it opens
their own rather than joining, because admitting them chained one pair's rule
into the next until a group ran down the screen. A declared topic is a fact its
author typed and still takes anybody. A group keeps the spine even
where the run names you; the mention is already marked by the line above the
run and by the tint on its row, and letting it take the spine cost the accent
the second block of every exchange the reader was in.

## Presentation settings

> **Proposed change:** `themes.md` lets a theme set these as defaults the
> reader can still override, and dissolves presets into theme files. Until
> that ships, what follows is current.

The spine, the clock's format, whether it is set before the spine or on either
side of the nickname, whether the name is stated in front of every line or once
above the run, and the angle
brackets an older client put round it are the reader's, on the settings
window's Appearance page beside the density and in
`src/lib/theme/presentation.ts`. They are settings
rather than tokens, for the density's reason: a theme is a set of token values,
and each of them changes what a component draws. The name on every line is the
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
it. The faces paint after the theme, so a theme cannot take back a font somebody
chose. The scale is not a token at all: the app sets its type in px, so a
font-size on the root moves nothing, and a CSS `zoom` would scale boxes without
scaling `window.innerWidth` — it goes to the webview's own zoom, where every
measurement scales together.

## Presets

> **Proposed change:** `themes.md` lets a theme set these as defaults the
> reader can still override, and dissolves presets into theme files. Until
> that ships, what follows is current.

A look is more than a palette, so `src/lib/theme/presets.ts` is what bundles
one: a theme, the timeline settings and the two faces, applied together and each
still the reader's afterwards. Classic IRC is the one that needed it — black
surfaces are not the old clients, the time and then `<nick>` at the head of a
run and no spine are the rest of it. What a preset does not touch is as
deliberate: the window scale, because it is an accessibility setting somebody
chose for their eyes, and the name in front of every line, because it decides
how much of the window a conversation takes rather than what it looks like. A
preset writes what somebody could have written by hand and stops existing;
nothing is ever marked as being in a preset. This is the shape that keeps a
theme a set of token values, which is the contract
`overrides.ts` enforces and the reason widening `theme.json` was refused.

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

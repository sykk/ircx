# The settings dialog

Moved unedited from `AGENTS.md`; only the headings are new.

All of it lives in a dialog over the conversation, in
`src/components/settings`, and **the dialog has no scrim**. That is the whole
of the design: what ruled a sheet out was never the overlay but the scrim,
because every control on the Appearance page changes how a conversation reads
and dimming the window behind dims the only evidence any of them can be judged
against. `SettingsOverlay` is told apart from the client by its own border and
shadow instead, and what it does not cover stays lit. It is modal all the same —
`aria-modal`, the focus trap in `useDialogFocus` — because the pages behind
cannot be worked while their own settings are being changed.

Two shapes were built before it and both are instructive. A second window kept
the evidence and cost a second webview, a copy of every setting crossing
between them, and a page that could not see a conversation. A pane of the
layout kept it and charged the tree: a leaf that was not a conversation, a
floor of its own for the divider beside it, and a second answer to "which pane
is the reader in" for everything that asks. The dialog keeps the evidence and
owes neither, so `AppState.settings` is a `SectionId | null` and nothing that
walks the panes has to be told to pass over it.

Escape and a click outside both close it, and both decline while a page has a
request in flight — `SettingsBusy`, which `Done` is already disabled by:
closing loses the answer. Escape from inside a field is not a close at all, on
`isTextEntry`, because that is how a value being typed is abandoned and the
token editor behind All colours… is nothing but fields.

The sample channel stays. `previewChannel.ts`, drawn by `buildRows` and
`renderRow` — the timeline's own — is what the page shows in the middle of the
dialog while the reader's real channel reads around it, and the only evidence
there is on a first run. It is the real render path because the components
under it read the presentation out of the store, so a preview cannot show a
layout the client would not, and it is scripted for what `groups.ts` makes of
it: a run, an addressed pair, a declared topic and a message in no group, which
are the four states a spine has. A `/me` line and a join are there for the
colours a classic theme draws only on those.

The Appearance page is three columns: the themes, the sample, and the controls.
The controls are the few that change a look the most (layout, density, text
size, accent, nickname colour, timestamps), and everything else is behind
Fine-tune. *Layout* and *Nickname and spine colour* each set several fields of
`Presentation` at once, because no one of those fields is a layout by itself; a
mix none of the choices describes shows nothing chosen and says where it was
set. A control is offered only where the theme in force answers to it: a classic
theme writes its lines from its own formats and reads none of the spine, layout,
bracket or width settings, so it is not shown them.

Clicking a part of the sample swaps the controls for that part's settings and
the tokens it is drawn in. `parts.ts` is the map from part to selector and
tokens, by kind of theme. The sample is inert, and hit testing passes over
inert elements, so `partAt` measures boxes and takes the smallest one around
the pointer; the wheel is forwarded for the same reason. *Styling*, above the
controls, is the same choice for a keyboard. The panel stands in the controls'
column rather than floating over the sample, because what it changes is what it
would cover. A setting offered in two places is one component in
`lookFields.tsx`.

A classic theme has a line builder besides, because its look is mostly in what
its lines say. It edits `theme.json`'s own `classic` section:
`classicEdits.ts` holds the parts a reader changed, per theme as token edits
are, `useClassic` lays them over the theme, and saving the look writes them out.
`lineItems.ts` takes a format apart into pieces that each hold the space in
front of them, so moving one never leaves two spaces or none. Most events are
not in the sample, so each line is drawn beside its own editor. A message
cannot lose its nickname or its text. There is no choice that clips a long
line: what was cut off could not be read anywhere.

Every token has a plain name in `TOKEN_CATALOGUE`, which is what the panel, the
save bar and All colours… call it. All colours… also shows the CSS name, for
somebody writing a `theme.css`.

The sections are `sections.ts`, and Networks is no longer the gap among them.
It was one for as long as settings was a window of its own: configuring a
network is the onboarding flow, its last step watches the connection it
started, and that window ran no event bridge to watch it with. A dialog inside
the client does, so `Connecting` reads the store the sidebar reads.

The flow moved whole rather than being written again — `NetworksPage` draws the
same `Onboarding` the first launch does, on a `start` that skips the chooser.
Which screen the page is on is `AppState.setup`, in the store rather than in the
component, because the entry points are not the component: the sidebar's `+`, a
network row's menu, the channel header's `⋮` and the palette each mean
"configure this one", and `openSetup` opens settings on Networks and names the
network in one write. Nothing else edits a network, which is what the
standalone dialog had become.

That form is the one screen in settings that claims Escape. The dialog declines
Escape from inside a field, so that a value being typed is what the key
abandons, and this form opens with a field focused — which left the key doing
nothing at all on a screen that used to close with it. It goes back to the
list, and focus goes back to the dialog with it: a field that unmounts leaves
focus on `body`, outside the React tree the dialog's own handler listens in.

A page that lays out against the window rather than against what holds it will
clip; the Appearance controls were found doing exactly that, and ask their container
rather than the viewport for the room to sit beside the preview. The dialog is
sized so that it has it on the window this app opens at.

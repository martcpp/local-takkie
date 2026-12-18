# HANDSET: how Takkie looks

Taken from two-way radios: a graphite body, one backlit display, and a single
orange key that only ever means you are on air. It applies to the desktop
app, the phone app and the terminal app.

The pictures in [handset/](handset/) are the design itself, exported from the
original PDF. This page says what they show and adds what they don't: states
the pictures leave out, and where the things the app has beyond the design go.

## Colour

Dark only: there is no light theme. In the app each colour is a CSS variable
of the same name, and components use the variables, never a literal.

| Name | CSS variable | Value | Used for |
|---|---|---|---|
| Graphite 900 | `--graphite-900` | `#17191A` | window background |
| Graphite 800 | `--graphite-800` | `#1F2224` | panels, channel keys |
| Graphite 700 | `--graphite-700` | `#2B2F31` | the talk key, raised parts |
| Line | `--line` | `#3A3F42` | borders, dividers |
| Text | `--text` | `#ECEAE3` | main text |
| Muted | `--muted` | `#A3A7A2` | labels, secondary text |
| LCD | `--lcd` | `#C9D1B7` | the display, the selected channel key |
| LCD ink | `--lcd-ink` | `#1C2318` | text on the display |
| Signal | `--signal` | `#FF5B1F` | you are transmitting, and nothing else |
| Receive | `--receive` | `#8CC8FF` | someone else is talking |
| Caution | `--caution` | `#F2C14E` | passphrase problems, warnings |
| Field edge | `--field-edge` | Muted 65% into Graphite 900 | the border of text fields and lists to pick from |

Signal and Receive are never the only sign of a state: a label, a lamp's
position or a shape always says the same thing.

### Readability

Checked in the E19.16 pass over every preview scene, desktop and phone:

- Text is at least 4.5:1 against what is behind it (Muted on Graphite 900 is
  7.2:1, LCD ink on LCD 10.2:1). Only disabled buttons and the unlit `88`
  behind the channel number, which is decoration, are fainter.
- Anything you have to find to use, such as a field's edge or a focus ring,
  is at least 3:1. Line is too faint for a field, so fields use Field edge.
  The focus ring is LCD, or LCD ink on the display, at 7:1 or more.
- Every control can be reached with Tab. The channel keys are one stop, and
  the arrow keys move between them.
- Icons and emoji are hidden from screen readers; the words next to them, or
  the button's label, say the same thing.
- Nothing animates. If something ever does, it stops for people who ask for
  reduced motion.

## Type

Both fonts ship inside the app (Takkie works without internet) and are
under the SIL Open Font License 1.1. Their licence texts ship with them,
from `apps/takkie-app/ui/public/fonts/`.

| Style | Font | Used for |
|---|---|---|
| Label | Archivo, condensed to 70 to 75% width, weight 600 to 800, capitals, a little letter spacing | section labels, the wordmark, the talk key |
| Body | Archivo, normal width, weight 400 to 650 | names, sentences, help text |
| Mono | JetBrains Mono, weight 400 to 800 | channel numbers, addresses, tags on the display, the terminal app |

## Parts

### Talk key

A wide key with horizontal ribs and a plate in the middle holding the label.

| State | Look | Label | Under it |
|---|---|---|---|
| Resting | Graphite 700 ribs, Text label | HOLD TO TALK | "Press and hold here, or hold Space", or the key picked in Settings (phone: "Press and hold") |
| Held | Signal, darker orange ribs, near-black label | TRANSMITTING | "Speaker muted while you talk" when half-duplex is on |
| Latched | Same as held | ON AIR | "Click the headset button to stop". Talking started with the headset button, which stops on its next click or after 30 s of silence |
| Blocked | Resting look, dimmed | HOLD TO TALK | Why: no microphone, no network |

Below the key on the desktop, with an (i): "Half-duplex is on: your speaker
is muted while you talk, like a real walkie-talkie." Only while it is on.

### Channel keys

Ten keys, 01 to 10, in mono. Graphite 800 with a Line border.

| State | Look |
|---|---|
| Empty | Number only |
| People on it | One short dash under the number per person, up to four; five or more show the count instead |
| Passphrase set | A small lock in the top-right corner |
| Selected | LCD background, LCD ink number and dashes |

The states combine: the selected key in the design has people and a lock.

### The display

The LCD panel at the top of the main screen.

- **Channel:** a large two-digit number in heavy mono, with an unlit "88"
  behind it like the segments of a real LCD, and a small "CH" beside it.
- **Tags**, mono capitals, top right: the state (filled), then OPEN or
  LOCKED with a lock (outlined), then "N HERE", the number of other people
  on the channel (outlined).
- **Status line**, body type: what is happening.
- **MIC meter:** 24 segments in LCD ink, unlit ones faint.

| State | Tag | Status line |
|---|---|---|
| Standby | STANDBY | Nobody on the channel: "Nobody else here yet". Otherwise the most useful note below, or "Channel 4 is free" |
| Receiving | RX | "mira-laptop is talking"; two or more: "mira-laptop and 1 more are talking" |
| Transmitting | TX | "You are talking on channel 4" |

The status line also carries what the app used to show elsewhere, in this
order of importance: no network, microphone blocked or lost, microphone too
loud or too quiet, someone with a different passphrase.

### People

A row per person on your channel.

| State | Mark on the left | On the right |
|---|---|---|
| Talking | Bars, Receive; the row is tinted Receive | "Talking" in Receive |
| Idle | Grey dot | "Idle" in Muted |
| Different passphrase | Warning triangle, Caution | "Different passphrase. You can't hear each other." in Caution (phone: "Wrong passphrase") |
| In the room | House | "In the room": the room echo guard isn't playing them |
| Muted by you | Crossed speaker | "Muted" |

On the desktop each row ends in a speaker button that mutes that person for
you only.

### Lamps

Two square lamps beside the wordmark, labelled TX and RX in mono. TX lights
Signal while you transmit; RX lights Receive while someone on your channel
talks. Off, both are Line grey.

## Screens

### 1. Desktop main screen

![Desktop main screen](handset/1-desktop.png)

- **Header:** TAKKIE, the lamps, STATION and its name, ADDRESS (the one
  others can add you by), Settings. With no network the address gives way
  to "No network".
- **Left:** the display, CHANNEL with the keys and their hint ("Keys 1 to 9,
  and 0 for 10"), the talk key and the half-duplex note.
- **Right panel:** ON CHANNEL 04 with the count, the people, OTHER CHANNELS
  (name and a CH key that switches there), and "Someone missing? Guest Wi-Fi
  often blocks discovery. Add them by address."
- **Footer:** MIC and SPEAKER with the device in use, VOLUME and Mute.
- **Log:** a collapsed LOG at the bottom of the right panel, not in the
  design: the latest line shows, a click opens the list.

### 2. Settings

![Settings](handset/2-settings.png)
![Settings, network](handset/3-settings-network.png)

A back arrow, TAKKIE SETTINGS, and "Changes are saved as you make them".
Sections, each a panel:

- **Station:** display name. It applies when you leave the field; left
  empty, the computer's or phone's own name is used.
- **Audio:** microphone and speaker pickers, the microphone's level, "Play
  test sound", and half-duplex. The speaker has a level too, so the test
  sound shows. On the phone there are no pickers: sound goes where the
  phone sends it, and the section says where that is now.
- **Sound** (not in the design): beeps, noise removal, even volume,
  clarity, room echo guard; on the phone the headset button and keeping the
  screen on.
- **Push to talk** (desktop only): the talk key with "Change key", and "Also
  work when Takkie is in the background". "Change key" takes the next key
  pressed, one key on its own, and Escape keeps the old one. It refuses keys
  the app or system needs, and says why: Shift, Ctrl, Alt and the Windows
  or Command key, Caps Lock, Escape, Tab, Enter, the number keys (channels),
  the arrows, Home and End, Print Screen and the menu key.
  In the background the key is a global shortcut: while Takkie runs, no
  other app gets it. So it has to be one nobody types with: F1 to F24 but
  not F12 (Windows keeps F12 for debuggers), Insert, Pause or Scroll Lock.
  A Mac keyboard has no Pause or Scroll Lock, and its F keys may need Fn.
  If another app already has the key, a Caution line says so and the choice
  stays, so picking another key fixes it. On Wayland apps can't listen for
  keys in the background: the box is greyed out with that sentence, and the
  key still works while Takkie's window is in front.
- **Channel passphrases:** a row per channel: Open with "Set passphrase", or
  a lock and "Passphrase set · until Takkie closes" with Change and Remove.
  Setting one opens the row: field, Show, Save, Cancel, and a Caution line
  when it is shorter than 12 characters. Escape cancels. A passphrase for
  the channel you are on applies at once; one for another channel when you
  switch to it. The keychain switch waits for #255; until then passphrases
  live in memory only, are never written to the settings file or the log,
  and come back on when the radio is turned off and on again.
- **Network:** manual peers, for networks that block discovery: a list
  with Remove and a field with "Add peer". Your own address is shown above
  the list (not in the design), since the phone's header has no room for
  it. An address that can't be one is refused with a Caution line saying
  why, and so is one already on the list. The list is kept between runs and
  called from the start. Adding or removing one while the radio runs
  applies at once, the same way the main screen's "Add them by address"
  does. Remove stops calling the address; someone already found stays
  until they leave. The main screen's add is for this run only and doesn't
  join the list.

Every choice is kept between runs. A microphone or speaker that won't open
when the radio starts gives way to the default, with a line in the log,
which shows at the bottom of Settings too. Settings is its own page in the
window's history, so the phone's back gesture returns to the radio.

Passphrases can also be set from the main screen: the OPEN or LOCKED tag on
the display opens the same editor for the current channel in a dialog, with
"Make it open" when the channel is locked.

### 3. Phone

![Phone, receiving](handset/4-phone-receiving.png)
![Phone, transmitting](handset/5-phone-transmitting.png)

Drawn at 390 by 844 points. One column: header (wordmark, lamps, a
settings button), display (tags stacked on the right), the keys in two rows
of five, ON CHANNEL, and the talk key at the bottom within reach of a thumb.

Not in the design, below the people list: Other channels, "Add them by
address", and the log. MIC, SPEAKER, VOLUME and Mute come last, under the
talk key, when you scroll to the end.

With large text the display tags, the channel keys and the people rows wrap
instead of running off the side. The channel number keeps its size.

Landscape and tablets: 48rem (768 points) wide or more gets the desktop
layout. A screen under 30rem (480 points) tall gets a short talk key.

### 4. Terminal app

![Terminal app](handset/6-terminal.png)

The same parts in text: the header with the lamps, a channel row with a dot
per person and `*` for a passphrase, a `CH 04` `RX` status line, ON CHANNEL
and OTHER CHANNELS side by side, the MIC bar, the log, the SPACE bar with the
talk state, the key legend and the push-to-talk mode. In true colour it uses
the palette, elsewhere 16 colours, and with `NO_COLOR` it still reads.

Without colour, tags are reversed text, a lit lamp is `■` and a dark one `□`,
and warnings in the log start with `!`. Rows go to the parts in this order,
and a small window leaves out what doesn't fit: the status line, the SPACE
bar, the channel row, the header, the key legend, the people lists, the MIC
bar, the log, the mode line. Under 64 columns OTHER CHANNELS is left out.

### Design language

![Design language](handset/7-design-language.png)

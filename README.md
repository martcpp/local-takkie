# local-takkie

Takkie is a push-to-talk walkie-talkie for your local network. Phones and
computers on the same Wi-Fi or LAN find each other on their own, pick one of
10 channels, and talk; no internet, server or account needed. It is a
terminal app and a desktop app for Windows, macOS and Linux, and an Android
app, and they all talk to each other.

The goal is that you speak Nigerian Pidgin, and the person beside you reads
it in their own language while you are still talking. The first step works
today: a laptop on the channel turns what people say in Pidgin into English
captions, with open models that run on the laptop itself.

## Captions: Pidgin into English

Start the terminal app with captions on, and everything said in Pidgin on
your channel, from a phone or a computer, shows up in English with the
Pidgin under it:

```bash
takkie --translate pcm:en
```

```text
┌🌍  Captions, Pidgin into English──────┐
│Phone · 27.2 s                        │
│On top of the injury, her uncle even  │
│didn't carry her to the hospital for  │
│treatment.                            │
│on top di injury and her uncle no even│
│carry her go hospital for treatment.  │
```

It needs about 4 GB of free memory and the models, which you set up once;
[docs/translation.md](docs/translation.md) says how. On a public test set,
speech to text makes 27% word errors, much of it spelling, since Pidgin has
no fixed spelling. A caption comes 15 to 30 seconds after the message ends
on a 4-core laptop. Captions give the gist, not a transcript. Nothing is
recorded, and nothing leaves the laptop.

## What works today

- **Talk:** hold the talk button and everyone on your channel hears you.
  Several people can talk at once.
- **10 channels**, and **private channels**: set a passphrase and the voice
  is encrypted, so people without it hear nothing
  ([docs/security.md](docs/security.md)).
- **A clear voice in a loud room:** noise removal, even volume, a clarity
  lift, and a guard against hearing someone twice when they are in the same
  room ([docs/audio.md](docs/audio.md)).
- **Captions** from Pidgin into English, in the terminal app.
- **Three apps:** the terminal app, the desktop app and the Android app.
  CI builds and tests the terminal and desktop apps on Windows, macOS and
  Linux; so far Takkie has been used on Windows laptops and Android phones.

## Try it

- **Android (8.0 or newer, 64-bit ARM):** download the APK from
  [Releases](https://github.com/martcpp/local-takkie/releases), open it and
  allow the install. Takkie asks for the microphone, notifications and, on
  Android 17, local network access.
- **Terminal app:** build it from source, as below, or take `takkie` from a
  release.
- **Desktop app:** build it from source; see
  [CONTRIBUTING.md](CONTRIBUTING.md#the-desktop-app).

Put two devices on the same Wi-Fi and the same channel, and they find each
other in a few seconds.

## What comes next

- **Live, two-way captions**
  ([E22](https://github.com/martcpp/local-takkie/issues/452)): the
  talker's own phone turns speech into text while they talk, and each
  listener reads it in the language they picked, Pidgin or English to start
  with.
- **More Nigerian languages and spoken translation** in the fellowship year,
  June 2027 to May 2028, with pilots in a church and a Rust Africa city.
- **Before v1.0:** desktop installers, long-run and packet-loss testing, and
  a user guide.

The plan is in [ROADMAP.md](ROADMAP.md) and progress is on the
[project board](https://github.com/users/martcpp/projects/3).

## What you need

To build the terminal app from source:

- **The latest stable Rust**, installed with [rustup](https://rustup.rs).
- **CMake**, because the Opus audio codec is compiled from C source.
- A microphone. Headphones help in a loud room; see
  [Troubleshooting](#troubleshooting) if you hear an echo.

Platform tools:

| Platform | Install |
|---|---|
| Windows | Visual Studio Build Tools with the "Desktop development with C++" workload, then `winget install Kitware.CMake` |
| macOS | `xcode-select --install`, then `brew install cmake` |
| Debian / Ubuntu | `sudo apt install build-essential cmake pkg-config libasound2-dev` |
| Fedora | `sudo dnf install gcc cmake pkgconf-pkg-config alsa-lib-devel` |

## Build and run

```bash
git clone https://github.com/martcpp/local-takkie.git
cd local-takkie
cargo run --release -p takkie-tui
```

That's it: by default it uses your computer's name, channel 1 and any free
port. Flags change that, for example
`cargo run --release -p takkie-tui -- --name alice --channel 2`. Run
`takkie --help` for all of them (`--port`, `--input-device`,
`--output-device`, `--list-devices`, `--peer`, `--ptt-mode`, `--translate`,
`--models`, `--log-level`, `--config`). The name, channel and devices you use
are remembered for next time. To try it on a single computer, just start two copies.

With a release download, run `takkie` (or double-click `takkie.exe` on
Windows).

## Using it

Other people show up in the lists a few seconds after they start, with `▶`
and a level bar while they talk. Press `?` in the app for the list of keys:

| Key | Does |
|---|---|
| `SPACE` | Talk. Hold it where your terminal can tell when you let go, otherwise press once to start and once to stop. The bottom line says which. |
| `T` | Switch between hold and toggle |
| `M` | Mute or unmute what you hear |
| `+` / `-` | Volume up or down |
| `↑` / `↓` | Pick someone in the lists |
| `X` | Mute or unmute the picked person, for you only |
| `B` | Beeps on or off |
| `N` | Noise removal: off, normal or strong |
| `L` | Even out a quiet or loud voice, on or off |
| `C` | Clarity lift: off, normal or strong |
| `R` | Room echo guard: don't play someone you can hear in the room |
| `D` | Show the microphone and speaker in use |
| `1`–`9`, `0` | Switch to channel 1 to 10 |
| `P` | Set or clear this channel's passphrase |
| `?` | Help |
| `Q` / `Esc` | Quit |

Your name, channel and devices are kept in a settings file, and the app shows
where it is when it starts. Everyone on the same channel hears each other;
choose one with the digit keys or `--channel`.

**Beeps.** Press `B` to hear a short tone when someone finishes talking and
another when you start. They are off by default, your choice is remembered,
and they are made on your own device, so nobody else hears yours.

**A clear voice.** Before your voice is sent, takkie removes background
noise, brings a quiet or loud voice to the same level, and lifts the part of
the voice that carries the words. All three are on by default; `N`, `L` and
`C` change them, and your choices are remembered. In a loud room, hold the
microphone close to your mouth or use a headset: no setting makes up for a
microphone that hears more room than voice. If the levels box says the
microphone is too loud or too quiet, move back or closer. What each stage
does is in [docs/audio.md](docs/audio.md).

**Private channels.** A channel is open by default: anyone on the same
network can listen and talk. Press `P` and type a passphrase to make it
private; everyone who should hear you sets the same passphrase on the same
channel, and a 🔒 shows in the header. People without it hear nothing and
can't talk into it. The passphrase is never saved to disk. What this does and
doesn't protect is in [docs/security.md](docs/security.md).

## Terminals

How well `takkie` works depends on the terminal, mostly on whether it tells
the app when a key is released (that decides hold-to-talk or toggle).

| Terminal | Talk key | Colours and resizing | Checked |
|---|---|---|---|
| Git Bash (mintty), Windows 11 | Hold | Good | Yes, v0.2.0 development build |
| Windows Terminal, PowerShell, cmd | Hold expected (Windows reports key releases) | Not tested yet | No |
| VS Code terminal, Windows | Hold expected | Not tested yet | No |
| kitty, foot, Ghostty, Alacritty, WezTerm | Hold expected (kitty keyboard protocol; WezTerm needs it switched on) | Not tested yet | No |
| macOS Terminal, iTerm2, GNOME Terminal | Toggle expected (no key releases) | Not tested yet | No |

The bottom line always shows the mode and why, for example
`PTT: hold (Windows reports key release)`. `T` switches, and
`--ptt-mode hold` or `--ptt-mode toggle` forces one.

Colours follow the terminal: the full palette where it says it has true
colour (`COLORTERM=truecolor`, Windows Terminal, iTerm2, WezTerm, VS Code,
Ghostty), its own 16 colours elsewhere, and none with `NO_COLOR` set. A small
window keeps the channel, who is talking and the talk key, and drops the
rest first.

## Troubleshooting

**People can't see each other.** Make sure everyone is on the same network
and the same channel, and allow the app through the firewall (Windows asks on
first run: allow it on private networks). It needs its UDP port and mDNS (UDP
5353). Guest Wi-Fi often stops devices from finding each other; if so, start
one side with the other's address, `takkie --peer 192.168.1.20:40000` (the
port is in the other app's header).

**No sound.** Run `takkie --list-devices` and pick one with `--input-device`
or `--output-device`; part of the name is enough. Press `D` in the app to see
what it's using, and watch the MIC bar and the level next to whoever talks.

**An echo, or a voice heard twice.** There are three kinds, and each has its
own fix:

| What you hear | Why | What to do |
|---|---|---|
| The voice sounds far away and smeared | The talker's microphone hears the room more than the voice | Hold the microphone close to the mouth, or use a headset. Noise removal softens it, but distance is the cause |
| A voice twice, a moment apart | You are in the same room as the talker: you hear the person, then the radio | The room echo guard (on by default, `R`) stops playing a talker your microphone hears through the air, and marks them as in the room. If it misses one, wear headphones or mute that person for yourself (`X` in the terminal app, the speaker icon next to their name in the app) |
| Your own voice comes back to you | The other side plays you on a loudspeaker with `half_duplex = false` in its settings | They switch half-duplex back on, or wear headphones |

Half-duplex, the default, mutes your speaker while you talk, which is what
keeps a loudspeaker from feeding the microphone. Takkie has no echo
cancellation.

**It won't start.** It prints one line saying why, for example a port that's
already in use or no microphone. Warnings and errors also appear in the
app's log and in the log file, whose folder is shown at startup. For
more detail, start with `--log-level debug`.

**CMake can't find Visual Studio** (Windows, building from source). If CMake
picks a Visual Studio version that isn't fully installed, point it at the one
you have, for example in PowerShell:
`$env:CMAKE_GENERATOR = "Visual Studio 17 2022"`.

## Development

Work on a branch from `develop` and open a pull request into `develop`;
`main` is only for releases. Before opening a PR, run the same checks CI
runs (formatting, clippy, tests and cargo-deny):

```bash
cargo xtask ci
```

`cargo xtask fmt` formats everything. The full workflow and code rules are in
[CONTRIBUTING.md](CONTRIBUTING.md), and how the apps look is in
[docs/design/handset.md](docs/design/handset.md).

## License

MIT, see [LICENSE](LICENSE). The app includes the fonts Archivo and
JetBrains Mono, under the SIL Open Font License 1.1; their licence texts are
in [apps/takkie-app/ui/public/fonts](apps/takkie-app/ui/public/fonts).

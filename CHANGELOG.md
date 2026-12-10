# Changelog

All notable changes to local-takkie. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/).

## [0.3.0-alpha.1] - 2026-12-10

### Added

- Re-announce the channel over mDNS when it changes
- Keys 1-0 switch channel
- Derive a channel key from a passphrase with Argon2id
- Seal and open packets with ChaCha20-Poly1305
- Per-sender replay window
- Show whether the channel is free, busy or ours
- Encrypt and verify packets on private channels
- Report peers whose passphrase doesn't match
- Set a channel passphrase with a masked input
- Mute one peer without muting everyone
- Pick a peer and mute or unmute them
- Scaffold the Tauri desktop app
- Optional beeps at the start and end of a transmission
- Turn the beeps on or off with B
- Tauri commands for the engine
- Engine events and live state in the frontend
- Main screen with channels, peers and sound controls
- Report the running microphone and speaker in the snapshot
- Push-to-talk button and per-peer mute on the main screen
- Android target for the Tauri app
- Microphone and network permissions, and a phone display name
- Ask for the microphone and notification permissions on Android
- Permission screen before the radio starts
- Hold the Wi-Fi multicast lock while the radio runs
- Microphone foreground service on Android
- Mobile layout with the talk button at the bottom
- Vibrate on talk start and stop, and a keep-screen-on switch
- Keep the radio through back, background and return on Android
- Show when there is no Wi-Fi or local network
- Show where sound comes out
- Log the engine's audio totals when they change
- Cpal 0.18 with real-time threads and low-latency audio on Android
- The headset button is push-to-talk
- The headset button talks only while held
- Click the headset button to talk, and stop by itself after 30 s of silence
- Voice lab to hear what the far end hears
- Voice chain with a low cut before the encoder
- Noise suppression with RNNoise in the voice chain
- Automatic microphone level
- Clarity stage that lifts the part of the voice that carries words
- 32 kbit/s Opus so the whole voice is sent, and optimised audio in debug builds
- Switches for noise removal, even volume and clarity in all apps
- Play every talker at the same level
- Hand each finished press to the app
- Traits and the caption worker
- Don't play a talker who is in the same room
- Speech to text and translation through local model servers
- HANDSET colours and fonts
- Header with the wordmark, TX and RX lamps, station and address
- The LCD display
- Channel keys 01 to 10
- Captions for what others say
- Keep the captions choice in the settings file
- Sign release APKs with the project key

### Fixed

- Beep when the last packet of a transmission arrives late
- Leave a gap between the status bar and the title
- Keep Wi-Fi and the CPU awake while the radio is on
- Pause the speaker while there is nothing to hear
- Keep enough audio queued for speakers that take big blocks, and reopen audio on request
- Reopen audio when a headset is plugged in or removed
- Follow the system default device when a headset is plugged in
- Announce again every few seconds, so a sleeping phone is found
- Count only sustained, clearly louder sound as speech
- Don't turn up an echo of the other device's speaker
- Ctutils 0.4.4 for RUSTSEC-2026-0385
- Drop the unmaintained pin-utils and chrono
- Url 2.5.9 and cookie 0.18.3 for RUSTSEC-2026-0592 and RUSTSEC-2026-0594
- Install the ALSA headers with plain apt
- Jiff 1.0 renamed Zoned to ZonedDateTime
- Point jiff-static at syn 3.0.10 so the lockfile matches
- Serde_json 1.0.157 for RUSTSEC-2026-0649, 0650 and 0659
- Free ports and printable model text
- Serde_json 1.0.157 and serde 1.0.230 for cargo-deny

### Documentation

- Roadmap order, Android before the rest of the desktop GUI
- Security threat model and the encryption part of the protocol
- Say what causes an echo and what to do about it
- DeepFilterNet is better in loud rooms but not adopted yet
- Opus neural loss hiding helps with bursts, decided after field data
- Echo cancellation is possible in pure Rust, and still not built
- On Android, our own voice processing, not the phone's
- How the voice is processed
- Even volume lifts at most 20 dB, and evening on the listening side is off
- The room echo guard and its key
- Keep the HANDSET design direction in the repo
- How to set up the caption models by hand

### Tests

- Two groups on different channels never hear each other
- Wait for the channel to report open before checking it
- Wait for the conversation snapshot instead of sleeping
- Wait for clean audio in the two-node test
- The speaker pauses when quiet and wakes for the first frame

### Build and CI

- Build and check the desktop app on three systems
- Install the Linux GUI packages with apt-get
- Bump taiki-e/install-action
- Bump the actions-minor-and-patch group across 1 directory with 2 updates

### Dependencies

- Bump @types/node in /apps/takkie-app/ui
- Bump toml_edit from 0.24.0+spec-1.1.0 to 0.25.15+spec-1.1.0
- Bump getrandom from 0.3.4 to 0.4.3
- Bump toml from 0.9.11+spec-1.1.0 to 1.1.6+spec-1.1.0
- Bump the cargo-minor-and-patch group across 1 directory with 2 updates
- Bump the cargo-minor-and-patch group across 1 directory with 8 updates
- Bump the npm-minor-and-patch group across 1 directory with 4 updates
- Bump the cargo-minor-and-patch group across 1 directory with 6 updates
- Bump the npm-minor-and-patch group across 1 directory with 7 updates
- Bump jiff from 0.2.38 to 1.0.2
- Bump mdns-sd from 0.21.7 to 0.22.1
- Bump the npm-minor-and-patch group across 1 directory with 7 updates
- Bump the cargo-minor-and-patch group across 1 directory with 5 updates

### Maintenance

- Faster dev builds, no debug info for dependencies
- Keep the VS Code file watcher out of build output
- Keep the VS Code file watcher out of build output
- Allow MPL-2.0 for audio_thread_priority

### Other

- Keep Wi-Fi and the CPU awake while the radio is on


## [0.2.0-alpha.1] - 2026-10-10

### Added

- Add ChannelId, PeerId, Seq and Passphrase
- Protocol v1 header types and encoder
- Protocol v1 decoder with typed errors
- Jitter buffer storage with reorder, dedupe and late drops
- Jitter buffer playout timing, delay limits and resets
- Jitter buffer FEC/PLC hints, stats and property tests
- DSP downmix, upmix and gain without allocation
- DSP mixing, soft limiter and level meter
- Push-to-talk state machine with hold, toggle and timeout modes
- Peer table with join, update and expiry events
- Audio I/O traits and fake devices for tests
- Negotiate stream config, preferring 48 kHz f32
- Resample capture audio to 48 kHz frames with rubato
- Resample 48 kHz frames to the playback device rate
- Real-time-safe input callback feeding an rtrb ring
- Real-time-safe output callback fed from an rtrb ring
- Open streams in every cpal sample format
- Tx thread with 20 ms framing and a push-to-talk gate
- Encode tx frames with Opus at 24 kbit/s with in-band FEC
- Lock-free mic level meter fed by the tx thread
- Per-sender Opus decoders fed from jitter buffers
- List audio input and output devices
- Open audio devices by name with a fallback to the default
- Mix thread paced by the speaker's ring fill level
- Cover lost packets with Opus FEC and concealment
- Mixer volume, mute, limiter and talking detection
- Half-duplex, muting playback while transmitting
- Recover from a lost audio device on the default one
- UDP transport with blocking receive and an in-memory fake
- Rx thread that decodes, filters and routes packets
- Send path to same-channel peers via an arc-swap snapshot
- Announce _takkie._udp over mDNS with one daemon and a TXT record
- Unregister from mDNS and stop the daemon cleanly on drop
- Browse mDNS for peers and apply peer news to the peer table
- Choose a reachable peer address and skip our own mDNS record
- Send Hello every 2 s and Bye on shutdown
- Peer thread that expires quiet peers and frees their decoders
- Send Hello and Bye to static peers so mDNS isn't required
- Public Engine API with config, start and commands
- Engine events and a lock-free snapshot for UIs
- Speaker level in the snapshot, measured after volume and mute
- Run the terminal app on the Engine and remove the prototype
- Tracing in the engine and daily log files for the terminal app
- Remember name, channel and devices in a settings file
- Join engine threads with a timeout on shutdown
- Command-line flags with clap
- Ratatui 0.30 with panic-safe terminal setup
- Detect key-release support and turn it on where the terminal allows
- Push-to-talk through the PTT state machine, with hold or toggle
- Main layout with header and peer list from the engine snapshot
- Level meters, buffer delay and a log panel fed by tracing
- Help popup and keys for mute, volume and device info

### Fixed

- Install cargo-deny as a binary instead of the Docker action
- Keep peers known across channels so audio resumes after a switch
- No audio after Bye, and late packets after Bye don't bring a peer back

### Changed

- Cut comments down to what matters
- Cut the peer table doc comments down
- Cut the PTT doc comments down

### Documentation

- ADR 0011 records the Android spike as a go
- Protocol v1 spec in docs/protocol.md
- How to check mDNS discovery on a real network
- Takkie flags in README and CLAUDE.md; fix the merged lock file
- README for the rebuilt terminal app, with a terminal compatibility table

### Tests

- Property tests for the protocol header
- Fuzz target for the packet decoder
- Keep the jitter proptest regression seed
- End-to-end audio pipeline with fake devices
- Two nodes on loopback exchange audio with static peers
- Give audio time to resume after switching back to the channel
- Wait for packets from background threads instead of one short receive
- Insta snapshots of the screens; wrap long log lines

### Build and CI

- Report takkie-core coverage with cargo-llvm-cov
- Fuzz the packet decoder on Ubuntu
- Build the fuzzer for the glibc target
- Create the fuzz corpus folder before running
- Keep the fuzz command on separate lines
- Run the release workflow on tags only, not on every pull request
- Restore the release workflow and dist config

### Dependencies

- Bump toml_edit from 0.23.10+spec-1.0.0 to 0.24.0+spec-1.1.0

### Maintenance

- Switch to opus 0.4 for libopus on every platform
- Drop a stray harness state file and ignore nested .claude folders
- Drop a stray blank line in Cargo.toml
- Discovery example runs the full peer stack with Hello and expiry
- Deny unwrap and expect across the workspace
- V0.2.0-alpha.1


## [0.1.1] - 2026-10-08

### Fixed

- Start with defaults when takkie gets no arguments

### Maintenance

- V0.1.1 (#159)


## [0.1.0] - 2026-10-08

### Added

- Add mdns

### Fixed

- Fix crate vulnerability
- Build libopus on Windows with CMake 4 and in debug builds (E1.8) (#128)

### Changed

- Refactor code
- Refactor code
- Fix formatting and clippy errors (#127)
- Move the code into takkie-engine and takkie-tui (E2.1b) (#131)

### Documentation

- Add project roadmap (#10)
- Rewrite the README (#129)
- Add ADRs for decisions D1 to D10 (#136)
- Add CONTRIBUTING.md, a PR template and issue templates (#137)
- Add a changelog generated with git-cliff (#149)

### Tests

- Prune tests that don't exercise project code (#123)

### Build and CI

- Replace the old workflows with ci.yml for all three OSes (#138)
- Run cargo-deny in CI (#139)
- Add a dist release workflow for the terminal app (#140)
- Add Dependabot for Cargo and GitHub Actions (E3.3) (#141)
- Bump actions/checkout from 6.1.0 to 7.0.1 (#144)

### Dependencies

- Bump the cargo-minor-and-patch group with 2 updates (#142)
- Bump mdns-sd from 0.17.1 to 0.20.0 (#145)
- Bump crossterm from 0.28.1 to 0.29.0 (#146)

### Maintenance

- Add Claude Code harness config (#122)
- Rename crate to local-takkie and binary to takkie (E1.2) (#124)
- Remove the 22 unused dependencies (E1.3) (#125)
- Delete obsolete files and tidy .gitignore (E1.4) (#126)
- Create the Cargo workspace and the three crates (#130)
- Share workspace metadata and lints across the crates (E2.2a) (#132)
- Add a release profile and rustfmt.toml (#133)
- Add cargo xtask for cross-platform dev commands (#134)
- Add cargo-deny for licences, advisories, bans and sources (#135)
- Add cargo xtask release to prepare a release in one command (E3.7) (#151)
- V0.1.0 (#153)
- Record the v0.1.0 squash on main as merged into develop

### Other

- Initial commit
- Added udp featuree
- Breaking thing to files
- Did refactoring
- Starting audio processing
- Add tui
- Added tui
- Added set up for other machince
- Making the inde wokr for all othe rdevice
- Uodate
- Added libatk1.0-dev
- Added some tool for linux work
- Added linux dependices
- Feature/fix missing opus dependency (#1)
- Clippy fix (#2)
- Clippy fix (#5)
- Fix audio sample rate on linux and mac (#6)
- Fix audio sample rate on linux and mac (#7)
- Added to rad.rs
- Sample rate (#8)
- Ptt fix
- Ptt issue (#9)
- Ppt issue
- Made some fix
- Setting for prod
- Added cmd for build
- V0.1.0 (#152)


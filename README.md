# Timer App

A presentation timer for the desktop, with a clock you can read from the back of the room. Built
in Rust with [GPUI](https://gpui.rs) and [GPUI Kit](https://crates.io/crates/gpui-kit).

## What it does

- **Time slots.** Give each part of an event a title and a length. Start, pause, continue, stop,
  reset or restart it.
- **Down or up.** Slots count down by default. Any slot can count up instead.
- **Warnings.** The clock turns red for a few seconds at 50%, 75% and 90% of a slot, and stays
  red when time is up.
- **Full screen and projector.** Fill this screen with the clock, or open it in its own window,
  which goes full screen on a second display if there is one.
- **Agendas.** Save a set of slots and add them all again next time. Slots you use often can be
  presets.
- **Chapters.** Export what happened as chapter markers, as text or WebVTT, for the recording.
- **Connect.** Phones on the same Wi-Fi can show the clock in a browser, and control it once they
  have the code.
- **Light and dark**, following the system until you choose.

Timers survive quitting: a running slot keeps its place while the app is closed.

## Keys

`⌘` is Control on Windows and Linux. Press `⌘/` in the app for the full list.

| Key | Does |
| --- | --- |
| Space | Start, pause or continue |
| ⌘. | Stop |
| ⌘R | Reset |
| ⇧⌘R | Restart |
| ⌘→ | Start the next slot |
| ⌘N | New time slot |
| ⇧⌘F | Full screen |
| ⇧⌘P | Projector window |
| ⌘K | Connect a phone |

## Connecting a phone

Connect is off until you turn it on. While it is on, anyone on the network with the address can
see the clock. Controlling it takes the six-digit code shown in the app, and five wrong tries
lock pairing for 30 seconds. Traffic is plain HTTP, so use it on a network you trust.

## Develop

You need [Rust](https://rustup.rs) and, optionally, [just](https://just.systems).

```sh
just dev       # run the app
just test      # run the tests
just lint      # formatting and clippy
just package   # installers for this system, into dist/
```

On macOS, GPUI also needs Xcode with its Metal toolchain.

The code is laid out in [AGENTS.md](AGENTS.md).

## Release

Push a `v*` tag. GitHub Actions builds the macOS and Windows installers and attaches them to a
release.

```sh
git tag v0.4.2
git push origin v0.4.2
```

## License

MIT

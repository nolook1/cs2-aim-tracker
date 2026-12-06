# CS2 Aim Tracker

A small desktop app that reads your Counter-Strike 2 demos (`.dem`) and shows how you aim,
with plain-language strengths and weaknesses. Everything runs locally.

![Overview](docs/screenshot-overview.png)

## What it measures

| Metric | What it means |
| --- | --- |
| Headshot kills | Share of your gun kills that were headshots |
| Head hits | Share of the bullets that hit someone that landed on the head |
| First bullet | Share of bursts whose first bullet hit (a new burst starts after a 0.3 s pause) |
| Spray (4+) | Hit rate of bullet 4 and later in rifle/SMG sprays |
| Accuracy | Share of all bullets that damaged an enemy |

Everything is also split by weapon, and the spray chart shows hit rate for bullets 1 to 10+.
Warmup and bots are ignored. Strengths and weaknesses compare your numbers to rough
"average player" ranges in `crates/aim-core/src/insights.rs`; tune them there.

![Details](docs/screenshot-details.png)

## Using it

1. Download a match in CS2 (Watch → Your Matches → download). Demos land in
   `Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\replays`.
2. Click **+ Add demos** or drop `.dem` / `.dem.zst` files on the window.
3. Pick yourself from the list of players once; the app remembers it.

Each demo is parsed once (a couple of seconds) and the results are cached, so reopening is instant.
Click a demo in the sidebar to see just that match, or **All matches** for the combined view.

## Building

Needs Rust 1.85+.

```sh
cargo run --release -p cs2-aim-tracker
```

On Linux you also need the usual GPUI libraries, e.g. on Ubuntu:
`sudo apt install libxkbcommon-x11-dev libwayland-dev libvulkan-dev libx11-xcb-dev libfontconfig-dev`.

There is also a command-line tool for debugging the analysis:

```sh
cargo run --release -p aim-core --bin aim-cli -- path/to/match.dem [steam_id64]
```

## Layout

- `crates/aim-core` – demo parsing ([source2-demo](https://github.com/Rupas1k/source2-demo)), aim metrics, insights. No UI code.
- `crates/app` – the GPUI desktop app.
- `patches/xattr` – a one-line fix for a GPUI dependency that no longer builds against current `libc` on Linux.

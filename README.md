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
| Spray (4+) | Hit rate of bullet 4 and later in rifle/SMG sprays, plus a chart for bullets 1 to 10+ |
| Accuracy | Share of all bullets that damaged an enemy |
| Crosshair placement | Degrees between your crosshair and the enemy's head when they came into view, split into vertical and sideways |
| Time to damage | Time from an enemy coming into view to your first hit on them |
| Shots while moving | Share of first bullets fired while moving too fast to be accurate, and accuracy standing vs moving |
| Flick vs pre-aim | First-bullet accuracy by how far your crosshair moved in the 150 ms before the shot |
| Duels | Opening duels won, 1v1 clutches won, time to kill, bullets per kill |
| Range | Accuracy at close (<13 m), mid and long (>30 m) range |
| Under pressure | Accuracy after taking damage, while flashed, and in the air |
| Special kills | Wallbangs, through smoke, no-scopes, while flashed, in the air |
| Trends | The key numbers per match, oldest to newest, in the "All matches" view |
| Trading | Only counts trades that were possible: someone saw the killer within 3 s or was within about 12 m. Shows how often a teammate was in position when you died, how many of those deaths were traded, and how many of your own trade chances you took |
| Where you die | Map callouts where you die most, and how many of those deaths had nobody in position to trade |
| Map and side filters | In "All matches", narrow every number to one map and/or to T side or CT side |
| Round impact | ADR, KAST, K/D, multi-kills, and your results in eco / half-buy / full-buy rounds |
| Utility | Enemies blinded per flash, team flashes, flash assists, HE and fire damage, grenades thrown, dying with grenades |
| Friends | In "All matches", your numbers side by side with teammates you played at least 2 of the shown matches with |
| Death review | On a single match: every death with round, spot, killer, and what went wrong (never saw them, alone, flashed, crosshair off, shooting on the move, grenades unused), with a Watch button that opens the replay 5 s before |

Everything is also split by weapon where it makes sense. Warmup and bots are ignored.
"Came into view" uses the game's own line-of-sight flag (the one the radar uses), so it is the
real moment the enemy became visible, not a guess. Strengths and weaknesses compare your numbers
to rough "average player" ranges in `crates/aim-core/src/insights.rs`; tune them there.

![Details](docs/screenshot-details.png)

## Using it

1. Download your matches (CS2: Watch → Your Matches; FACEIT: match room → Watch demo).
   CS2 saves them in `Steam\steamapps\common\Counter-Strike Global Offensive\game\csgo\replays`.
2. Click **+ Add demos** and select as many `.dem` / `.dem.zst` files as you like, click **Add folder**
   to add every demo in a folder, or drop files and folders on the window.
3. Pick yourself from the list of players once; the app remembers it.

### Replay

Select a match and open the **Replay** tab for a top-down view of every round: players with
health and view direction, smokes, fires, flashes, HEs, the bomb, deaths and a kill feed.
Pick a round, drag or click the timeline (your kills and deaths are marked on it), and play at
0.5× to 4×. Nuke and Vertigo get Upper/Lower buttons; players on the other level are faded.

The map is the game's own radar image. The first time you open a map, its radar PNG and
overview file (world coordinates) are downloaded once from a public copy of the CS2 overviews
([2mlml/cs2-radar-images](https://github.com/2mlml/cs2-radar-images)) and cached. To use your own,
put `<map>.png` and `<map>.txt` (e.g. `de_mirage.png`, `de_mirage.txt`) in the `radars` folder
next to `settings.json`. If neither works, the app falls back to a map drawn from where players walked.
The demo is read again when you open the replay, which takes a few seconds.

![Replay](docs/screenshot-replay.png)

### Heatmaps

Open the **Heatmaps** tab (on "All matches" or a single match) to see layers on the radar for one
map at a time, combining the matches in range and filtered by side:
where you play (time alive), where you get kills, where you die, where you win fights
(green = more kills than deaths, red = the opposite), where you're killed from (the killer's spot),
where you deal damage, and your utility (where your smokes, fires, flashes and HEs went off).
Positions are saved with each analysed match, so heatmaps don't re-read the demos.

![Heatmap](docs/screenshot-heatmap.png)

### FACEIT and auto-import

Open **FACEIT & auto-import** in the sidebar:

- **Watched folders:** new `.dem`, `.dem.zst` and `.dem.gz` files in these folders are added
  automatically (checked every 10 s). Your Downloads folder (and CS2's replays folder, if found)
  are watched by default. Demos you remove with × are not re-added.
- **FACEIT account:** enter your nickname and a free Data API key (developers.faceit.com → create an
  app → API Keys → Client-side key). The app lists your last 20 FACEIT matches with score and result,
  and marks which demos you already have. **Get demo** opens the match room; click *Watch demo* there,
  and the downloaded file is picked up from Downloads automatically.

Fully automatic downloads aren't possible without FACEIT's separate Downloads API, which needs an
approved application ([docs](https://docs.faceit.com/getting-started/Guides/download-api)).

Demos are parsed two at a time (a second or two each) and the results are cached, so reopening is instant.

The sidebar lists matches newest first as **map · score**, with a **W / L / T** badge from your side's
point of view, and the date. Demos don't store when the match was played, so the date is the file's
date (the earlier of created and modified), which is usually when you downloaded it.

- **All matches** combines your last 10, 20 or 30 matches, or every match (picker at the top right).
- Click a match to see stats for that game only.

## Windows download

Every push builds `CS2-Aim-Tracker.exe` with GitHub Actions (Actions tab → latest "Windows build" run →
Artifacts). Pushing a tag such as `v0.1.0` also publishes it as a release.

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

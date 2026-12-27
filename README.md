# Aim Lens

A lightweight mouse-aim coach for shooters on Windows. It records your mouse while a game is in front, then explains your aim in plain words: flicks that go past the target or stop short, time to settle, hand wobble, shots fired while still moving, and whether your mouse signal is clean.

Works with Call of Duty, Valorant, Counter-Strike 2, Apex Legends, Overwatch 2, Fortnite and Marvel Rivals, and any other shooter you add.

![Overview](docs/screenshots/overview.png)

## Download

Get the latest version from the [Releases](../../releases) page.

| File | What it is |
|---|---|
| `AimLens-Setup.exe` | The full app for Windows 10 and 11: the tray recorder and the window. |
| `AimLens-<version>-linux-x64.zip` | The window and the command-line reports for Linux, to look at sessions recorded on Windows. Recording itself needs Windows. |

On Windows, double-click `AimLens-Setup.exe`, for the first install and for every update. It finds the folder Aim Lens is already in and updates it there; sessions and settings stay. If you have several Aim Lens folders, it offers to copy their sessions into one. It needs no administrator rights. The file isn't signed, so Windows may show "Windows protected your PC": click **More info**, then **Run anyway**.

## What you get

- **Tray recorder** (`AimLens.exe`, under 1 MB): about 2 to 4 MB of RAM and next to no CPU. Records only while a game you switched on is in front, and stops 90 seconds after you leave it.
- **The window** (`AimLensStudio.exe`): close it while you play.
  - **Overview**: the short answer for a session, the key numbers, and a slider that shows what a different sensitivity would do.
  - **Sessions**: every recording with its game. Rename, add notes, fix settings, filter by game, export everything as CSV for a spreadsheet or Python.
  - **Compare**: up to 6 sessions overlaid, from the same game or different ones.
  - **Trends**: every session in order, with sensitivity and game changes marked, plus your in-game accuracy and which Aim Lens number moves with it. Also adds sessions together to show which flicks go wrong: small or wide, left or right, early or late.
  - **Aim test**: real hits and misses at your sensitivity, 15% lower and 15% higher, without telling you which is which.
  - **Calibrate**: a 5-stage blind adaptive sensitivity finder (±35% down to ±5%) that scores accuracy, speed and flick control automatically, plots how it converged, saves history and applies the recommended sensitivity in one click. For Call of Duty there is a second test for the ADS sensitivity multiplier, done zoomed in with the right button held (it assumes the game's defaults: ADS Sensitivity Type "Relative", Monitor Distance Coefficient 1.33).
  - **Mouse check**: your mouse's real report rate in about 4 seconds.
  - **Settings**: mouse DPI and a games list with each game's sensitivity, ADS multiplier, fire rate, field of view and window title or program. "Windows seen in front" links a game's window in one click if it isn't recognised. "Same feel as" lists the matching sensitivity for your other games.

| Sessions | Compare |
|---|---|
| ![Sessions](docs/screenshots/sessions.png) | ![Compare](docs/screenshots/compare.png) |

| Trends | Settings |
|---|---|
| ![Trends](docs/screenshots/trends.png) | ![Settings](docs/screenshots/settings.png) |

![In-game accuracy](docs/screenshots/accuracy.png)

The screenshots show simulated sessions.

## Games

| Game | Degrees per mouse count at sensitivity 1 | Right button = aim down sights |
|---|---|---|
| Call of Duty (Black Ops 7, Black Ops 6, Warzone, MW) | 0.0066 | yes |
| Valorant | 0.07 | yes |
| Counter-Strike 2 | 0.022 | no |
| Apex Legends | 0.022 | yes |
| Overwatch 2 | 0.0066 | no |
| Fortnite (X-axis sensitivity in %) | 0.005555 | yes |
| Marvel Rivals | 0.0175 | no |

For any other game, **Add another game** asks for its window title or program name (like `game.exe`) and the distance your mouse travels for a full 360° turn, and works out the game's scale from that.

## Anti-cheat safety

- Reads the mouse with standard Windows Raw Input, like any program can.
- Spots the game only by window titles, class names and program names (the list Task Manager shows): the window in front, and the other open windows while no game is in front.
- Never opens or reads the game process, draws no overlay, sends no input, installs no hooks or drivers, needs no admin rights.

Only each game's maker can say for certain what its anti-cheat accepts.

## Limits

- It can't see targets or hits in the game. Flick quality is judged on aimed flicks: ones followed within 0.6 s by a shot or by aiming down sights. A held trigger counts as rounds at the fire rate you set for the game. "Misses" are estimates. The Aim test gives real hit counts, and you can type in the accuracy the game shows after a match to compare.
- While a game is in front, Windows hands background programs the mouse in bundles of about 125 a second. No movement is lost; the Mouse check measures the real rate.

## Build from source

```
cargo test
cargo build --release --target x86_64-pc-windows-gnu
cargo build --release
```

The second line makes the Windows `.exe` files (cross-compiled with mingw). The third builds the Linux window and command line.

To make the setup file, attach the programs to it:

```
R=target/x86_64-pc-windows-gnu/release
target/release/AimLensSetup --pack AimLens-Setup.exe $R/AimLensSetup.exe $R/AimLens.exe $R/AimLensStudio.exe USER-GUIDE.txt
```

- `src/setup.rs`, `src/install.rs`: the setup file.
- `src/main.rs`, `src/win.rs`: tray recorder, Aim test and mouse check (Windows only).
- `src/studio/`: the window (egui).
- `src/analysis.rs`: the analysis. `src/games.rs`: the games list and each game's scale. `src/store.rs`: settings and the session index. `src/synth.rs`: simulated players for tests.

See `USER-GUIDE.txt` for how to use it.

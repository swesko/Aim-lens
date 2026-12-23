# Aim Lens 2.1

A lightweight mouse-aim tracker for shooters on Windows: Call of Duty, Valorant, Counter-Strike 2, Apex Legends, Overwatch 2, Fortnite, Marvel Rivals, and any other game you add. It records your mouse while a game is in front and explains your aim afterwards in plain words: flicks that go past or stop short, time to settle, hand wobble, shots fired while still moving, and whether your mouse signal is clean.

## Anti-cheat safety
- Reads the mouse with standard Windows Raw Input, like any program can.
- Spots the game only by the title and class name of the window in front.
- Never opens or reads the game process, draws no overlay, sends no input, needs no admin rights.

## Parts
- `AimLens.exe` (`src/main.rs`, `src/win.rs`): tiny tray recorder, Aim test and mouse check.
- `AimLensStudio.exe` (`src/studio/`): the window (egui) with Overview, Sessions, Compare overlays, Trends, Aim tests, Mouse, Settings and Log.
- `src/analysis.rs`: the analysis. `src/games.rs`: the games list and each game's sensitivity scale. `src/store.rs`: settings and the session index. `src/synth.rs`: simulated players for tests.

## Build
Cross-compile from Linux with mingw:

```
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
cargo test
```

See `USER-GUIDE.txt` for how to use it.

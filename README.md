# Chain Reaction (Rust)

## Build

Needs Rust (https://rustup.rs; on Windows choose the MSVC default, it will ask for the VS C++ Build Tools).

    cargo build --release

The game is `target\release\chain-reaction.exe`. It is one self-contained file: fonts, icon and music are inside it,
and there is no console window. Copy it anywhere and run it. Settings are saved to `settings.txt` next to the exe,
so put it in a folder the player can write to (not Program Files).

## Develop

    cargo run          # debug build, keeps the console for errors
    cargo test         # rules + AI tests

## Playing against the AI

In the setup screen, tap a colour's ball to cycle: off, player, AI (Easy), AI (Hard). This works in classic and in Nuclear Reaction.
In Nuclear Reaction the AI also fires its character's abilities: Easy as soon as its meter is full, Hard only when it clearly
beats its best orb move. Online rooms and Sandbox stay human-only.

## Release

Run `release.bat`: it runs the tests, builds, and zips `dist\chain-reaction-<version>-windows.zip`.
It then offers to publish a GitHub release using `RELEASE_NOTES.md` (needs the GitHub CLI, `gh`, and the commits pushed).

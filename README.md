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

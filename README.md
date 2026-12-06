# OPPW4 modkit

OPPW4 modkit replaces Glubus' `moveset_patcher` and `skin_patcher` for One Piece: Pirate Warriors 4 while maintaining
compatibility with existing mods.

## Features

- Per-character moveset and effect edits, including shared data
- Support for multiple moveset mods affecting the same character
- Additional costume slots (experimental)
- Configurable mod settings
- Enemy level and stage script editing
- Model part visibility by move

## Installation

Requires Steam build `21009213`, [Glubus' modloader](https://github.com/Glubus/oppw4-modloader) and
[Glubus' patcher v0.2.1](https://github.com/Glubus/oppw4-patcher/releases).

1. Place `dinput8.dll` from the patcher release next to `OPPW4.exe`.
2. Delete any existing moveset and skin patcher plugin folders:
   - `plugins/moveset_patcher/`
   - `plugins/skin_patcher/`
   - Community Moveset Plugin (contains `moveset_patcher.dll`)
3. Extract the [latest release](https://github.com/acedonuts/oppw4-modkit/releases/latest) into the game folder.

Linux/Steam Deck launch options: `WINEDLLOVERRIDES="dinput8=n,b" %command%`

## Mod settings

For mods installed as folders, the modkit generates `settings.toml` with the default values if needed. ZIP mods can
include their own `settings.toml`.

Edit `settings.toml` in the mod folder and restart the game.

### Launch options

- `name=value`: Set a value for every mod with that setting.
- `mod_id.name=value`: Set a value for one mod.

Example: `%command% stage_levels.level=25`

Environment variables with matching setting names also work.

Priority: `mod_id.name` > `name` > environment variable > `settings.toml`.

Launch options do not modify the settings file. Invalid launch options fall back to the file value, and invalid file
values fall back to the default. The modkit logs invalid values.

## For mod authors

For new mods:

- `mod.toml`: `plugins = ["oppw4_modkit"]`
- Lua: `require("oppw4_modkit")`

Mod authoring documentation is in progress.

## Crash reports

Attach `plugins/oppw4_modkit/logs/crash-<time>.txt` when reporting a crash, if available.

## Uninstallation

Delete `plugins/oppw4_modkit/`.

## Credits

Thanks to Glubus for their work and documentation, which made OPPW4 modding much more accessible.

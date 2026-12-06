# OPPW4 modkit

OPPW4 modkit is a plugin for One Piece: Pirate Warriors 4. It extends Glubus' `moveset_patcher` and includes Glubus'
`skin_patcher`.

## Features

- Moveset and effect edits for one character, with no change to other characters that use the same data
- Mods that edit the same character can load together
- Extra costume slots (experimental)
- Mod settings, which Steam launch options can override
- Enemy level and stage script edits
- Model parts that show only during specified moves

## Requirements

- The Steam version of OPPW4, build `21009213`
- [Glubus' modloader](https://github.com/Glubus/oppw4-modloader)
- `dinput8.dll` from [Glubus' patcher v0.2.1](https://github.com/Glubus/oppw4-patcher/releases)

## Installation

1. Put `dinput8.dll` in the game folder, next to `OPPW4.exe`.
2. On Linux or Steam Deck, set the Steam launch options to `WINEDLLOVERRIDES="dinput8=n,b" %command%`.
3. Delete these old plugin folders if you have them:
   - `plugins/moveset_patcher/`
   - `plugins/skin_patcher/`
   - the Community Moveset Plugin folder, which contains `moveset_patcher.dll`
4. Download the [latest release](https://github.com/acedonuts/oppw4-modkit/releases/latest).
5. Extract it into the game folder, next to `OPPW4.exe`.

## Mod settings

Some mods have settings. For a folder mod, the modkit writes a `settings.toml` file into the mod folder with the
default values. To change a value, edit that file. Then restart the game. A zip mod can include its own
`settings.toml`.

Steam launch options can override a setting:

- `name=value` sets the value for every mod that has that setting.
- `mod_id.name=value` sets the value for one mod.

For example, `%command% stage_levels.level=25` sets `level` to 25 for the mod `stage_levels`. An environment
variable with the setting name also works.

The modkit uses the first value it finds in this order: `mod_id.name`, `name`, the environment variable, then
`settings.toml`. Launch options do not change `settings.toml`. The modkit writes each bad value to its log. The modkit
ignores a bad launch option, and the setting keeps its value from `settings.toml`. A bad value in `settings.toml`
uses the default.

## For mod authors

New mods use `plugins = ["oppw4_modkit"]` in `mod.toml` and `require("oppw4_modkit")` in Lua. Mods that use
`moveset_patcher` or `skin_patcher` still load.

The modkit refuses `keep_higher` in `[[shared.stage_level]]`. Version 0.5.0 accepted it.

The [documentation](docs/README.md) describes the recipe format, settings, enemy levels, stage scripts, model parts
and the limits of each edit.

## Crash reports

After some crashes, the modkit writes `plugins/oppw4_modkit/logs/crash-<time>.txt`. If that file exists, attach it to
your crash report.

## Uninstallation

Delete `plugins/oppw4_modkit/`.

## Credits

Thanks to Glubus for their work and documentation, which made OPPW4 modding much more accessible.

# OPPW4 modkit

`oppw4_modkit` loads moveset edits and skin mods for Glubus' One Piece: Pirate Warriors 4 loader.
It combines `moveset_patcher` and `skin_patcher` in one plugin.

## Requirements

- Glubus' loader https://github.com/Glubus/oppw4-modloader
- `dinput8.dll` https://github.com/Glubus/oppw4-patcher/releases
- The Steam version of the game, build 21009213

## Install

1. Download `dinput8.dll` from Glubus' v0.2.1 release.
2. Put it in the game folder next to `OPPW4.exe`.
3. If you play on Linux or Steam Deck, set the game's Steam launch option to
   `WINEDLLOVERRIDES="dinput8=n,b" %command%`.
4. Delete these old folders, if you have them:
   - `plugins/moveset_patcher/` and `plugins/skin_patcher/` from 0.3.0.
   - The community Moveset Plugin's folder, the one that contains `moveset_patcher.dll`.

   Keeping old plugin copies can load the same plugin twice.
5. Download the modkit zip from https://github.com/acedonuts/oppw4-modkit/releases/latest.
6. Extract it next to `OPPW4.exe`.

## Choose the plugin name

New mods use `plugins = ["oppw4_modkit"]` in `mod.toml`.
Then `require("oppw4_modkit")` gives you the moveset functions and skin character methods.

The old names, `moveset_patcher` and `skin_patcher`, remain as aliases.
You do not need to rename those plugin references in old mods.
This does not mean every old edits file still works: see `keep_higher` below.

This is an extended version of `moveset_patcher`, originally made by Glubus. Their work, and documentation of their process, is the reason modding OPPW4 has become much more accessible.

## Moveset edits

You can load moveset changes for playable characters:

- Copy shared move data to change one character without changing others that use the original.
- Add a costume instead of replacing one. This is a proof of concept.
  - Still a work in progress. Lightly tested, worked for playing as PTS Brook.
- Ship only changed values, rather than a full copy of the character's data.
- Load edits for the same character together. For overlapping value edits, the one that loads last wins.

The modkit can still refuse some combinations of edits.
The CLI manual explains the edit formats and checks: [CLI README](crates/oppw4-modkit-cli/README.md).

## Mod settings

A data mod loads changes from an edits file. Declare settings with `[[setting]]` in that file.
A setting is either a whole number with `min` and `max`, or true or false.
The `level` field in `[[shared.stage_level]]` can use `{ setting = "name" }` instead of a fixed number.

For a folder mod, the modkit tries to write `settings.toml` beside the edits file when it has no settings file.
The new file holds each setting's default. Edit it to change a value.
The modkit reads settings from zip mods but does not write a settings file into a zip.

Launch options override the file for that launch. They never change the file:

- Use `name=value` to set a value for every mod with that setting.
- Use `mod_id.name=value` to set it for one mod.
- An environment variable with the setting's name also works.

Priority runs from `mod_id.name=` to `name=`, then the environment variable, then the file value.
At the same priority, the last launch-option value wins.
A bad value is logged and leaves the current value unchanged.

### Switch an edit block on or off

Any edit block can have `when`. Use `true`, `false`, or a setting condition:

- `{ setting = "name" }` holds when a true-or-false setting is true.
- `{ setting = "name", is = false }` holds when it is false.
- Compare a number setting with one of `above`, `at_least`, `below` or `at_most`.
  For example, use `{ setting = "level", above = 12 }`.
- A list holds only when all its conditions hold. List 2 conditions to make a range.

The modkit reads `settings.toml` and launch options before it checks `when`.
A block whose `when` does not hold changes nothing.
The log lists each block a setting switches off.

## Enemy levels

Use `[[shared.stage_level]]` to set enemy levels:

- `missions`: `"all"`, or a list of mission ids.
- `skip`: missions to leave alone. Use it with `missions = "all"`.
- `pages`: pages to write.
- `level`: 1 to 30, or a setting whose whole range stays within those limits.
- `difficulties`: columns to write, from 0 (Easy) to 3 (Super Hard). Leave it out to write all 4.

The modkit refuses `keep_higher` from 0.5.0 mods.
To keep hard missions at their own level, choose one of these:

- List only the missions to change with `missions`.
- Use `skip` with `missions = "all"`.
- Write only some columns with `difficulties`.
- Put the block behind a true-or-false setting with `when`.

## Stage scripts

The modkit can edit stage-script entries 2426 to 2625:

- `[[shared.script_block]]` adds a block of records at the end.
- `[[shared.script_set]]` changes one field of one record the game ships.

The CLI README's "Stage scripts" section lists the fields and checks.

## Show a model part during moves

Put `parts_toggle.toml` in a mod folder and add `[[parts_toggle]]` blocks.
Each block needs `character`, `part` and `moves`:

- `character` is the runtime character id.
- `part` is the `.grp` part name hash.
- `moves` lists move ids.

The part stays hidden outside those moves. The plugin checks the local player's move to decide when to show it.
This needs the parts hook to install and the model to contain that part.

## Effect table sizes

`OPPW4.exe` has fixed table sizes for entries 3359 and 3360 and section 2 of entry 32.
When mods add rows, the plugin tries to raise those sizes to match. Mods need nothing extra for this.

- Entry 3359 and section 2 of entry 32 must each stay below 0xFFFF (65,535) rows.
- Entry 3360 must stay at or below 0xFFFF rows.

The plugin tries to build the edits at game start, before the game sets up its systems.
If the entry hook fails, it waits for the first LINKDATA open.
It refuses to raise sizes if the checked game objects already exist or the expected code bytes differ.

Look for `effect bounds:` in the log:

- `patched sites=...` gives the counts after a successful patch.
- `vanilla counts, nothing patched` means the served counts match the game's original counts.
- `refused reason=...` explains a failure.

The log also has entry-hook and per-site lines. A write failure can leave some sites patched.
A refusal after an earlier successful patch does not undo that patch.

## Crash reports

For certain faults inside `OPPW4.exe`, the plugin tries to write `plugins/oppw4_modkit/logs/crash-<time>.txt`.
A report needs the crash handler to install and the file write to succeed.
If a report exists, attach it when you report a crash.

## Uninstall

Delete the `plugins/oppw4_modkit/` folder.

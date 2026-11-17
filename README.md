# OPPW4 moveset patcher

Two plugins for Glubus' One Piece: Pirate Warriors 4 loader:

- `moveset_patcher` loads changed character movesets.
  - This is an extended version of `moveset_patcher`, originally made by Glubus. Their work, and documentation of their process, is the reason modding OPPW4 has become much more accessible.
- `skin_patcher` is Glubus' skin plugin. There are no changes. It's included for convenience and potential future changes.

## What the moveset patcher does

Loads moveset changes for playable characters. The updates to this version let mods do a few new things:
- Change one character's moves without changing anyone else's.
  - A lot of characters share move data. Recoloring Zoro's sword wave used to recolor it for Mihawk and every other character that uses the same effect.
- Proof of concept: allows adding new costumes to a character, rather than replacing one.
  - Still a work in progress. Lightly tested, worked for playing as PTS Brook.
- Mods only include the values they change.
  - Before, making a move hit harder or attack faster meant shipping a full copy of the character's data. Now a mod ships only the changed values.
  - This lets mods that edit the same character load together. If two mods change the same value, the one that loads last wins.

## Requirements

- Glubus' loader https://github.com/Glubus/oppw4-modloader
- `dinput8.dll` https://github.com/Glubus/oppw4-patcher/releases
- Steam version of the game, build 21009213

## Install

1. Download `dinput8.dll` from Glubus' v0.2.1 release and put it in the game folder, next to `OPPW4.exe`.
2. If you play on Linux or Steam Deck, set the game's Steam launch option to
   `WINEDLLOVERRIDES="dinput8=n,b" %command%`.
3. Delete the old Moveset Plugin's folder from `plugins/` (the one containing `moveset_patcher.dll`).
4. Extract the new moveset patcher next to `OPPW4.exe`.

## Uninstall

Delete the `plugins/moveset_patcher/` and `plugins/skin_patcher/` folders.

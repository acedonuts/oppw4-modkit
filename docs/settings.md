# Settings

## Settings: `[[setting]]`

A `[[setting]]` is a value that the user picks after the mod is built: a whole number from `min` to `max`, or
true/false. A true/false setting has `true` or `false` as its `default`, and takes no `min` or `max`. A number
setting needs both, with the default between them. `level = { setting = "name" }` in `[[shared.stage_level]]` takes
a number setting's value, and `when` on any edit block reads either kind. The plugin reads settings at load, so a
recipe with settings builds with `--patch` only. `edits.toml` keeps the `[[setting]]` blocks as written.

At load, the plugin reads `settings.toml` from the mod folder, next to `edits.toml`. When the file is not there,
the plugin writes it with every default and a comment for each setting. A zip mod reads `settings.toml` from inside
the zip. When the zip has none, the mod gets the defaults, and the plugin writes no file. A new value takes effect
after a relaunch:

```
# Settings for Stage levels: every stage at one enemy level. Change a value, save, and relaunch the game.

# Enemy level of every stage
# 1 to 30, default 20
level = 20
```

A missing value keeps its default. A value that is not a whole number from `min` to `max` keeps that setting's
default. A true/false setting also takes `on`/`off` and `1`/`0` (1 is on), in the file (bare `on`/`off` too) and in launch
options; any other value keeps its default. A file that does not parse
keeps every setting's default. The edits stay in all of these cases. The plugin log has one
`settings mod=... recipe=...:` line for each problem, and one with the values in use. The plugin logs and ignores a
name that is not a setting.

Launch options override the file for every launch that has them, and the plugin never writes them to the file.
In Steam's launch options, `%command% level=25` sets `level` from the command line. `%command% stage_levels.level=25`
sets it for that mod only, and `level=25 %command%` sets it from an environment variable. A `mod_id.name=` word
beats a `name=` word, which beats the environment. A bare name applies to every loaded mod with that setting. Each
override logs a line such as `level=25 from launch options (command line)`. The plugin logs a bad value and keeps
the file value. It ignores words that name no setting.

## Switching a block: `when`

Every edit block takes an optional `when`: each `[[shared.*]]` block, `[[row]]`, and the ops of a `[moveset]` or
`[[extra_moveset]]` (`copy_records`, `copy_move`, `copy_move.set`, `add_record`, `set` and `delete`). The
`[moveset]` and `[[extra_moveset]]` tables take no `when`. A `when` is one of these:

- `true` or `false`
- `{ setting = "name" }`, naming a true/false setting. It holds when the setting is true.
  `{ setting = "name", is = false }` holds when it is false, and `is = true` is the same as no `is`. `is` goes
  only with a true/false setting, and never with a comparison word.
- `{ setting = "name", above = N }`, naming a number setting, with exactly one of `above` (value > N), `at_least`
  (value >= N), `below` (value < N) or `at_most` (value <= N)
- a list of those conditions, which holds when every one holds:
  `[{ setting = "level", above = 12 }, { setting = "special_training" }]`. A range is two conditions on one
  setting: `[{ setting = "level", above = 12 }, { setting = "level", at_most = 20 }]`.

At load, the plugin leaves out a block whose `when` is false. The block writes no bytes, and it cannot conflict
with another block or get the mod refused. The build checks every block, so two `[[row]]` blocks of one recipe may
set one word to different values only when their `when`s can never both hold: a setting on which their conditions
leave no value (`at_most = 1` against `at_least = 2`), or `is = true` against `is = false`. Any other pair is
refused as "set twice in this mod". A block without `when` always applies. A `copy_move.set` goes with its
`copy_move`. The parser still checks a `when = false` block, so a typo in it (a mission out of range, a bad width)
refuses the recipe. A `when = false` block is left out of every build.

```toml
[[setting]]
name = "special_training"
label = "Also change Special Training"
default = false

[[shared.stage_level]]
missions = [204, 205, 206, 207, 208, 209, 210]
pages = "all"
level = { setting = "level" }
when = { setting = "special_training" }
```

A `when` that names a setting makes the recipe load-time, so it builds with `--patch` only. The parser refuses:

- a `when` that names a setting that does not exist
- a plain `{ setting = "name" }` on a number setting
- a comparison on a true/false setting
- a condition with more than one of `above`, `at_least`, `below` and `at_most`
- an empty list, `when = []`

`build` checks the recipe twice. The first pass has every setting at its default, and a failure there fails the
build. The second pass turns on every true/false setting that a `when` names. Number settings keep their defaults,
so a comparison is judged at the default value. A block with `is = false` on such a setting is off in the second
pass, so only the first pass or the load checks it for conflicts.

Blocks whose comparisons exclude each other, such as two ranges on one setting, can write the same bytes without a
conflict. A conflict that happens only at another value of a number setting is found only at load. A conflict
between two blocks in the second pass prints this warning, and the build goes on with the first of those settings
off:

```
warning: with every when setting on: <conflict naming both blocks>; settings involved: <mod_id.name, ...>; the patcher refuses the mod at load when these are on together
```

So two blocks that are alternatives can ship in one recipe. The plugin refuses the mod at load only when the
user's settings turn both blocks on. Every other failure in the second pass fails the build, such as an unknown
entry. The mod's files pin the vanilla entries of every block.

At load, the plugin decides each block after it reads `settings.toml` and the launch options. So
`%command% special_training=true` turns the block on for every launch that has it. Each block that a setting
switches off logs one line, such as `shared.stage_level block switched off: when setting special_training is false`
or `row block switched off: when setting level = 12 is not above 12`. The line names the first condition in the
list that fails. `oppw4-modkit apply` decides each block the same way, with the settings file next to the
`edits.toml`.

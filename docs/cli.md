# Commands

`oppw4-modkit` reads LINKDATA_A entries and builds mods from recipe files. `moveset-dump` runs `dump` only.

```
oppw4-modkit dump    <LINKDATA_A.BIN> <entry> [--format bin|hex|json] [--out file] [--typed-words]
oppw4-modkit view    <LINKDATA_A.BIN> <0|3|17|19|50|67> [--where field=value]... [--json]
oppw4-modkit build   --linkdata <vanilla LINKDATA_A.BIN> --out <dir> [--single|--patch|--shared-mod [--shared-id id]] [--dry-run] [--allow-unresolved] <recipe.toml>...
oppw4-modkit check   --linkdata <LINKDATA_A.BIN> [--payload entry:file]... (all | <entry> | <recipe.toml>)...
oppw4-modkit ids     <LINKDATA_A.BIN> [id]... [--free-from id [--count n] [--step n]]
oppw4-modkit convert --linkdata <vanilla LINKDATA_A.BIN> (--report | --out <dir>) [--entry n] [--register-on name] <mod dir>
oppw4-modkit apply   --linkdata <vanilla LINKDATA_A.BIN> [--out <dir>] [--set [mod_id.]name=value]... <edits.toml>...
```

`oppw4-modkit help` prints this list with a line on each command. A number in an argument can be decimal or `0x`
hex. The entry number of `dump` and `view` is decimal only.

## dump

`dump` prints one entry as JSON (the default), as hex text, or as raw bytes with `--format bin`. `--out` writes it
to a file. When word 0 of the entry is a section count from 1 to 128, the JSON lists the sections. Otherwise it
shows the entry as one section. `dump` splits each section of a moveset (18 sections) into records. Words print as
hex. With `--typed-words`, a word below 1,000,000 prints as `u32`, and `0xffffffff` prints as `i32` -1. A larger
word prints as `f32` when its float value is from 0.001 to 100,000, and as hex otherwise.

## view

`view` prints six shared tables with named fields, one row per line, or one JSON object per row with `--json`.
`--where field=value` keeps the rows whose field equals the value. Repeat it to keep only the rows that match every
filter. A field that the table does not have is an error, and the error lists the fields.

```
oppw4-modkit view LINKDATA_A.BIN 0 --where owner=0x45
oppw4-modkit view LINKDATA_A.BIN 3 --where actor=59
oppw4-modkit view LINKDATA_A.BIN 17 --where map=61 --where skill_row=1666
oppw4-modkit view LINKDATA_A.BIN 19 --where row=41
oppw4-modkit view LINKDATA_A.BIN 50 --where row=185
oppw4-modkit view LINKDATA_A.BIN 67 --where group=713
```

| Entry | What it is | Fields |
|---|---|---|
| 0 | Skill table (the specials): `0x834` rows of `0x2c` bytes. Per-actor default loadouts follow the rows and do not show. | `row`, `index`, `charge`, `name_id`, `slot_index`, `slot` (derived: 310 + n below 25, 410 + n - 25 up to 49), `owner`, `owner2`, `mode`, `kind`, `form`, and unnamed `g24` to `g3a` |
| 3 | Costume lists: actor rows `0` to `0x2d8`, `0x44` bytes each. Only rows with a list or a count show. | `actor`, `category` (row `+0x06`), `count` (the list's entry count), `prompt_off` (row `+0x3c`), `s0` to `s13` (list positions, 65535 when empty) |
| 17 | Growth maps: 7191 nodes of 60 bytes from `0xa0c` | `id`, `map`, `index`, `stat`, `skill_row` (entry 0 row), `support`, `x`, `y`, `links`, `b38`, `cap` (level cap), and unnamed `n18` to `n3a` |
| 19 | Skill table (the equippable passives): 101 rows of `0x74` bytes from the payload start, with no header | `row`, `id`, `effect` (the entry 50 row), `slot_cost`, `gate` (`1` implemented, `0xff` not) |
| 50 | Skill effect values: a 16-byte header, then 250 rows of `0x20` bytes | `row`, `a0` to `a4` (set A, levels 0 to 4, `u16` at `+0x00`), `b0` to `b4` (set B at `+0x10`) |
| 67 | Form groups: a 16-byte header, then `{group, actor, 0, 0}` rows | `row`, `group`, `actor`, `w2`, `w3` |

Offsets are positions in the entry. The game's copy of an entry 0 row starts 0x10 bytes earlier, so the game's
`+0x1c` (slot index) is `+0x0c` here. An unnamed entry 0 field is `g` plus its game offset, and an unnamed entry 17
field is `n` plus its offset. These names follow `tools/charmap.py` in the OPPW4 research project, whose notes say
what is known about each field.

## ids

`ids` prints where each id is used, or `free`. Run it before a recipe gives an id to a new row or move.

An id is used when it equals any word of any row of entries 59 to 64. It is also used when it equals any word of
any record of a moveset entry (68 to 267). So a section 3 row that fires attack X uses X, and so does an entry 59
row that names entry 64 row X. A float or a frame count equal to X also counts, so pick another id.

`--free-from id` lists the first `--count` unused ids (10 by default), from that id upward in steps of `--step`
(1 by default). A start next to the id you copy keeps the new id near its relatives. In Robin's partner moveset
(entry 164), for example, 93 move ids sit between `0x62638` and `0x629fd`. Whether the game cares about id ranges
is not known.

```
oppw4-modkit ids LINKDATA_A.BIN 0x62962 0x6296b
oppw4-modkit ids LINKDATA_A.BIN --free-from 0x62962 --count 5
```

`build` runs the same check on the new id of every `copy_move` and `row_copy`, and refuses an id that the vanilla
archive uses. `apply` at load skips that check. It refuses an id that the edited moveset or table already has.

## check

`check` runs the link check on moveset entries. It reports a row that names any of these:

- a move with no section 1 record
- an owner that is neither a move nor a section 0 `w0`
- a slot with no section 0 row
- a condition with no entry 66 row

It also reports a section 0 row linked to `0x5d7` (no move) on a slot that a section 7 row targets. The same goes
for a slot that vanilla never links to `0x5d7`. The game calls a null action record there.

Each target is `all` (every moveset entry), one entry number, or a recipe. For a recipe, `check` checks the
movesets that the recipe builds, and checks its `[[row]]` and `[[need]]` blocks as `apply` does.
`--payload entry:file` takes that entry's bytes from the file instead of the archive. Some vanilla rows do not
resolve. The game ships them, so the check lets them through. `check` exits 1 when it reports a row.

## build

`build` turns recipes into mods. Every edit reads the vanilla archive, so pass a `LINKDATA_A.BIN` that no mod has
changed.

After the build, `build` runs the link check on the movesets that each recipe builds. A finding stops the build,
and nothing is written. With `--allow-unresolved`, findings print as warnings and the build goes on. `--dry-run`
prints the report and the mods it would write, and writes nothing.

`build` has four layouts. Install one layout's mods for a recipe, never two, because they change the same entries.

### Rows layout (the default)

One mod per recipe. `build` builds the recipe's `[shared]` edits alone on the vanilla archive. The mod ships them as
`[[row]]` patches in its own `edits.toml`, one for each row that differs from vanilla. `mod.lua` registers the
moveset, then calls `patch("edits.toml")`. A recipe with no moveset gives a mod with `mod.toml`, `mod.lua` and
`edits.toml` only.

This layout refuses two recipes whose rows clash. A clash is one word set to two values, one key added twice, or a
row that one recipe replaces and the other deletes. A `hit_bits` edit becomes a replace of the whole word. So two recipes
that set different bits of one entry 64 word clash here. This layout also refuses a recipe with `[[row]]`,
`[[need]]` or `[[shared.costume_add]]` blocks. Ship `[[row]]` and `[[need]]` blocks in an `edits.toml` as written,
and build `costume_add` with `--patch`.

### Split layout (`--shared-mod`)

One mod per recipe that changes a moveset, plus one shared mod. The shared mod merges the shared-table edits of
every recipe: entries 0, 3, 17, 19, 50, 59 to 64 and 67, and the `cell_set` entries. It ships only the entries
that some recipe changes. Its id is
`oppw4_shared_tables`, or the id that `--shared-id` gives, and no recipe may use that id. A recipe with no
moveset gets no mod of its own, and its edits go into the shared mod.

The shared mod exists because two mods that each ship a whole entry 0 overwrite each other. The plugin keeps one
whole payload per entry, and a later mod's payload replaces it with a `replaced whole by` warning
(`set_entry_patch` in `plugins/oppw4_modkit/src/state.rs`).

### Single layout (`--single`)

`--single` builds exactly one recipe into one mod, with the moveset and the shared tables in one `mod.lua`. The
older Python builders made mods in this layout, and the golden tests use it.

### Patch layout (`--patch`)

One mod per recipe, with its edits and no game data. `mod.lua` calls
`require("oppw4_modkit").patch("edits.toml")`. `edits.toml` is the recipe plus a `[vanilla]` table with the
CRC32 of each vanilla entry that the recipe reads. A recipe with settings, stage levels or stage scripts builds in
this layout only.

The `oppw4_modkit` plugin in this repository runs `build::apply` on the player's own `LINKDATA_A.BIN` the first
time the game opens it. The plugin also answers to the name `moveset_patcher`. At load:

- The plugin refuses a whole mod when its `[vanilla]` table lacks the CRC of an entry it reads. It also refuses a
  mod with a CRC that differs from the player's archive, which means another game build. The log names the entry.
- Mods apply in mod id order. Where two mods write one byte of a shared table with different values, the later
  mod wins. The log prints a `later wins:` line.
- The moveset edits of several mods replay onto one copy of the entry, in mod id order. Where two mods set one
  word differently, the later mod wins. An edit that cannot go on top of the earlier result refuses the later mod,
  and the earlier mod stays applied. `build --patch` checks recipes on one moveset the same way.
- A `[shared]` edit applies to its table first, and the row patches of every mod apply on top. [Row patches](rows.md)
  says how they settle a clash.

### What `build` refuses

- Two recipes that write one byte of entry 0, 17, 19 or 50 with different values. The error names both recipes,
  the edits and the byte. Edits that agree, or that touch different bytes of one row, merge.
- Two recipes that write one `cell_set` cell (entry 40) with different values. The error names both recipes,
  their row and field, and the first byte where they differ. Equal values merge.
- Two recipes whose `costume_add` blocks write one byte of entry 3 with different values: a list position, an
  actor's count or a variant's flags byte. Equal values merge.
- Two recipes whose `costume_add` blocks leave one actor's costume list different, even on different slots. Each
  recipe counts against vanilla, so one count byte cannot cover both.
- One recipe that sets a bit of entry 64 and another that clears it. Bits that agree, and different bits of one
  word, merge.
- Two recipes that set one word of an entry 59 row to different values.
- Two recipes that have the same mod id.
- Two recipes that change the same moveset entry, in a layout that ships whole entries. `--patch` merges them as
  `apply` does, and refuses only an edit that cannot go on top of the earlier recipe's result.
- Two recipes that add different rows under one new key with `row_copy`. Identical rows merge.
- A `row_copy` or `copy_move` whose new id the vanilla archive uses (see `ids`), or whose source has no rows.
- A `skip` or `set` in a `copy_move` that matches no copied record.
- A moveset `set` that matches no record, or a `copy_records` key that the target already has.
- A growth node lookup that does not find exactly one node. An entry 64 move id or entry 59 attack id that is not
  on exactly one row.
- A field name that the table does not have, and unknown keys in a recipe.
- A recipe that changes nothing, a `[moveset]` with no `register_on`, or `lua = "direct"` with more than one
  `register_on` name.
- An `[[extra_moveset]]` without a `[moveset]`, one moveset entry listed twice, or shared-table edits without
  `shared.register_on`.

### Output

For each mod, `build` writes `<out>/<mod id>/` with:

- `mod.toml` and `mod.lua`
- `<mod id>.lua` and `<mod id>.bin`, the moveset payload, when the recipe has a `[moveset]`
- `edits.toml`, in the rows layout, when the recipe has shared-table edits
- `entryN.lua` for each shared table that the mod ships whole, as `return "<hex>"`. These are entries 0, 3, 17,
  19, 50, 59 to 64 and 67, and entry 40 for a `cell_set`. The same hex is in `mod.lua`, which the loader reads.

With `--patch`, each mod folder holds `mod.toml`, `mod.lua` and `edits.toml` only.

## convert

`convert` turns a mod folder that ships whole entries into an edits-only mod, the layout that `build --patch`
writes. It reads what the mod hands the plugin:

- the moveset Lua table that `oppw4_modkit.moveset_file(...)` loads, built into bytes as the plugin's
  `payload.rs` builds it
- the `payload_hex` strings in `mod.lua`, with their `target_entry`
- the `[[row]]` and `[[need]]` blocks of an `edits.toml` that the mod already passes to `patch()`

The moveset's entry is the payload's `entry` field, and `--entry` overrides it. `register_on` is the first
`character.find("...")` name in `mod.lua`, and `--register-on` overrides it. A `<name>.bin` or `entryN.lua` that
differs from what the plugin reads is noted and not used.

```
oppw4-modkit convert --linkdata LINKDATA_A.BIN --report mods/my_mod
oppw4-modkit convert --linkdata LINKDATA_A.BIN --out out/my_mod mods/my_mod
```

`--report` writes nothing. For each moveset section that differs from vanilla, it lists the records added,
deleted, changed and moved. It lists every change it cannot write, or the ops it would use when there is none.

### What it writes

`--out <dir>` gets `mod.lua` (the `--patch` one), the input's `mod.toml` as written, and an `edits.toml` with:

- `[mod]`
- a `[moveset]` with `copy_records`, `add_record` and `set` blocks
- `[[row]]` blocks for each shared table that the mod replaces whole (the diff that the rows layout writes)
- the input's own `[[row]]` blocks, as written
- the `[vanilla]` CRCs that `--patch` writes, for the entries the recipe reads. A row patch's `was` and `row`
  words check its table instead.

One `edits.toml` can hold `[moveset]` and `[[row]]` together. `build` refuses only `[[row]]` patches on a table
that a `[shared]` edit also rebuilds. `convert` lists the input's other files, such as skins and textures, and does not
carry them.

`convert` picks the ops this way:

- `copy_records` for added records of a key that the target moveset lacks. They must equal every record of that
  key in one other vanilla moveset, section by section.
- `add_record` for every other added record, in the mod's order, with `append = true` when the key is already
  there
- `set` for each changed record, by position, after the adds. The `where` starts at the key word and grows one
  word at a time until it matches exactly the records meant. A set whose new words are another pending set's old
  words runs after that set. So a record that takes its neighbour's words is not hit twice.

Sometimes the plain alignment finds deleted records in a section that did not shrink. Then `convert` pairs the
records by position, or by key when records were added. The mod rewrote them in place, key words included. `--report` marks
such sections "paired by position".

### What it refuses

`convert` emits only ops that `build::apply` accepts. When a change cannot be written as an op, it writes nothing.
It prints each such change with its entry and reason, and with its section and record when it has them:

- a deleted record, or one moved to another place. `convert` emits no `delete`, and no op moves a record.
- an added record in section 10. `add_record` takes sections 0, 7 and the keyed sections.
- an added record under a key that the section already has, when the section is not keyed on word 0. The same
  goes when it has the same word 1 as a record of that key.
- a change to one of several identical records that a `set` cannot tell apart, or a cycle of changes that trade
  words (a swap)
- bytes outside the records, such as header words 1 to 3 or the bytes after the records
- a section without fixed records, or a record count that does not fit the section
- a shared table that `tables.toml` does not list, or a change to bytes outside its rows
- row patches of the input that split rows for a moveset (`for`)

### Proof

When nothing is refused, `convert` runs `build::apply` on the emitted `edits.toml` and the vanilla archive. It
compares every entry with the entries the original mod gives: its payloads, plus its own row patches applied to
vanilla. An entry that one side lacks counts as vanilla. A refusal by `apply` fails the command with its reason,
and one byte that differs fails it with the entry and offset. Then no mod is written.

## apply

`apply` runs `build::apply`, the load-time step that the plugin runs on the `edits.toml` files of the installed
mods. It prints the plugin's log (`build::log_lines`). For each mod in id order, the log has every edit written,
every refusal with its reason and every `later wins:` override, then a summary line. With `--out`, `apply` writes
`entryN.bin` for every entry that differs from vanilla. It exits 1 when a mod is refused.

```
oppw4-modkit apply --linkdata LINKDATA_A.BIN --out out/applied mods/my_mod/edits.toml
```

A mod with `[[setting]]` blocks takes its values from the `settings.toml` next to its `edits.toml`, as the plugin
does. Without that file, the defaults apply. `--set name=value` (repeatable) and the environment then override
them, as launch options do in the plugin. `--set mod_id.name=value` beats `--set name=value`, which beats an
environment variable named after the setting. `mod_id` is the name of the folder that holds `edits.toml`.

Before the log, `apply` prints any problem and override lines, then `<id>: settings name=value ...`. Then it
prints one `<id>: <kind> block switched off: ...` line for each block that a `when` turns off. Those blocks are
left out. A mod with nothing left to apply prints `<id>: nothing left to apply` and is skipped.

```
oppw4-modkit apply --linkdata LINKDATA_A.BIN --set special_training=true --out out/applied mods/my_stage_levels/edits.toml
```

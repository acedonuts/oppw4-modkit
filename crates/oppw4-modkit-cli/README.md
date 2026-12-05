# oppw4-modkit-cli

`oppw4-modkit` reads LINKDATA_A entries and builds mods from recipe files. `moveset-tool` is the same program
under another name, and `moveset-dump` runs `dump` only.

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
`require("moveset_patcher").patch("edits.toml")`. `edits.toml` is the recipe plus a `[vanilla]` table with the
CRC32 of each vanilla entry that the recipe reads. A recipe with settings, stage levels or stage scripts builds in
this layout only.

The `oppw4_modkit` plugin in this repository runs `build::apply` on the player's own `LINKDATA_A.BIN` the first
time the game opens it. The plugin also answers to the name `moveset_patcher`. At load:

- The plugin refuses a whole mod when its `[vanilla]` table lacks the CRC of an entry it reads. It also refuses a
  mod with a CRC that differs from the player's archive, which means another game build. The log names the entry.
- Mods apply in mod id order. Where two mods write one byte of a shared table with different values, the later
  mod wins. The log prints a `later wins:` line.
- The moveset edits of several mods replay onto one copy of the entry, in mod id order. An edit that cannot go on
  top of the earlier result refuses the later mod, and the earlier mod stays applied.
- A `[shared]` edit applies to its table first, and the row patches of every mod apply on top. "Row patches"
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
- Two recipes that change the same moveset entry, or that have the same mod id.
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

- the moveset Lua table that `moveset_patcher.moveset_file(...)` loads, built into bytes as the plugin's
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

## Recipe format

A recipe is a TOML file. Numbers can be decimal or `0x` hex.

```toml
[mod]
id = "luffy_oni_gear4"        # folder name and moveset file name; letters, digits, _ and -
name = "Onigashima Luffy: Gear 4 in place of Scythe and Gavel"
creator = "acedonuts"
lua = "probe"                 # optional: "direct" (default) or "probe", see below

[moveset]                     # optional: replace one moveset entry
entry = 234                   # the LINKDATA_A entry to replace (moveset index + 68)
register_on = ["luffy"]       # character.find() names

[[moveset.copy_records]]      # copy every record of these actions from another moveset
from_entry = 68
keys = [0x74e, 0x74f]

[[moveset.set]]               # set words on every record that matches
section = 0
where = { w0 = 0x712 }        # word index = value, or a list of allowed values
set = { w3 = 0x74e }

[[moveset.delete]]            # remove every record that matches
section = 0
where = { w0 = 0x2cd8, w1 = 0x156 }

[shared]
register_on = ["luffy_oni", "luffy"]   # needed when the recipe edits a shared table

[[shared.form_group]]         # entry 67: add {group, actor, 0, 0}
group = 713
actor = 0x22e

[[shared.skill_copy]]         # entry 0: copy row `from` over row `to`
from = 3
to = 1664
# keep = ["index", "slot_index", "owner"]   # the default: fields of `to` that stay

[[shared.skill_set]]          # entry 0: set named fields of one row
row = 1664
set = { charge = 800 }

[[shared.growth_copy]]        # entry 17: copy fields from one node to another
from = { map = 1, skill_row = 4 }
to = { map = 61, skill_row = 1666 }
# fields = ["b38", "cap"]     # the default

[[shared.growth_set]]         # entry 17: set named fields of one node
node = { map = 61, skill_row = 1651 }
set = { cap = 3 }

[[shared.skill_row_set]]      # entry 19: set named fields of one skill row
skill = 41                    # skill row 0..100
set = { slot_cost = 3 }

[[shared.effect_set]]         # entry 50: set named cells of one effect row
skill = 41                    # or row = 185; a skill resolves through its entry 19 `effect` word
set = { a0 = 999 }            # set A level 0. b0..b4 are set B

[[shared.hit_bits]]           # entry 64: set or clear bits of one word in a move's row
move = 0x4c90                 # the row whose word 0 is this move id
word = 20                     # 1..23; rows are 96 bytes
set = [21]                    # bit numbers, 0..31
# clear = [3]

[[shared.attack_set]]         # entry 59: set whole words of one attack object's row
attack = 0x48bd               # the row whose word 0 is this attack id
set = { w10 = 0x3fa00000 }    # w1..w47; w10 is the damage scale of the object's hit (1.25 here)

[[shared.row_copy]]           # entries 59 to 64: add rows under a new key, copied from the vanilla rows of `from`
entry = 59
from = 0x62962
to = 0x6296c
set = { w10 = 0x3e4ccccd }    # optional; w1 and up of every copied row (0.2 here)
children = true               # entry 59 only: also copy the attack's entry 60, 61 and 62 rows

[[shared.row_add]]            # entries 59 to 64: add one whole row written in the recipe
entry = 60                    # 59..64
words = [0x2af8, 2, 0x000b0000, 0x2b74, 0xbf800000, 0xbf800000, 0xbf800000, 1, 0, 0xffffffff, 0x2d64, 0xffffffff]

[[shared.cell_set]]           # a fixed-row table (entry 40): set one value at a byte offset in one row
entry = 40                    # entry 40 is the only table cell_set knows so far
row = 10                      # 0..199 (Hancock)
field = 0x5e                  # the character type u16 in the row
width = 2                     # 1, 2 or 4 bytes
value = 0                     # 0 Power, 1 Speed, 2 Technique, 3 Sky

[[setting]]                   # a value the user sets in the mod's settings.toml (--patch only)
name = "level"                # letters, digits or _
label = "Enemy level of every stage"  # optional; a comment line in settings.toml
default = 20                  # must be from min to max
min = 1
max = 30

[[setting]]                   # a true/false setting: default is true or false, no min or max
name = "special_training"
default = false

[[shared.stage_level]]        # entry 6: one enemy level for missions and pages (--patch only)
missions = "all"              # "all" or a list of mission ids, 0..249
skip = [0, 36, 37, 38, 39]    # with missions = "all": missions left alone
pages = "all"                 # "all" (every page a mission uses) or a list of page numbers, 0..60
level = { setting = "level" } # shown level 1..30, or a number; the row written is level - 1
difficulties = [0, 1, 2, 3]   # optional, default all four: the difficulty columns written, each 0..3 once
when = { setting = "special_training" }  # optional on any edit block: true, false, a condition on a setting
                              # or a list of conditions; a block whose when is false is left out
                              # (see "Switching a block: when")

[[shared.script_block]]       # stage script, entries 2426 to 2625: append one block after the entry's own blocks (--patch only)
entry = 2507                  # 2426 to 2625
parent = 0                    # u32
key = 115                     # u32
flags = [0x05, 0x00]          # the block's two flag bytes
conditions = ["ff00000000000000000000000000000000000000000000000000000000000000"]  # each a 32-byte record as 64 hex digits; 0 to 255
effects = ["4100070005000000000000000000000000000000000000000000000000000000"]    # each a 32-byte record as 64 hex digits; 0 to 255
when = { setting = "hyper_level", at_least = 3 }  # optional; see "Switching a block: when"

[[shared.script_set]]         # stage script, entries 2426 to 2625: set one field of one record of a vanilla block (--patch only)
entry = 2547
block = 306                   # index of a block the vanilla entry already has
record = "effect"            # "effect" or "condition"
index = 0                     # the record's index in that block
offset = 4                    # byte offset in the 32-byte record, 2 to 31
width = 2                     # 1, 2 or 4 bytes, little-endian
from = 0xffff                 # the vanilla value; refused when the vanilla field differs
value = 0
when = { setting = "hyper_level", at_least = 5 }

[[shared.costume_add]]        # entry 3: give an actor one more costume (--patch, --single or --shared-mod)
actor = 59                    # entry 3 row, 0..0x2d8 (Brook (New World))
character = "Brook (New World)"  # optional guard; refused if the character map names another actor
variant = 29                  # the costume record put in the list, 0..0x2bf
slot = 1                      # optional; default the first empty position; must be 0..3 and empty
flags = 0x05                  # optional, default 0x05; OR'd into the variant's flags, never cleared
rec02 = 8                     # optional u16 writes into the variant's record: +0x02,
rec04 = 8                     #   +0x04,
preview = 8                   #   +0x06 (the preview mapping),
rec08 = 8                     #   +0x08; the four are select-screen and preview ids
```

`lua` picks the shape of the generated `mod.lua`:

- `direct` (the default) calls `character.find(name):replace_movesets(moveset_patcher.moveset_file(...))` on
  one character, so the recipe must name exactly one `register_on` character. In a `--single` mod that also edits
  shared tables, `direct` registers them with `moveset_patcher.moveset({ payload_hex = ..., target_entry = N })` on
  `shared.register_on[0]`.
- `probe` writes a `register` helper that tries each known `moveset_patcher` call form on each character in turn.
  The O. Luffy mod uses this form and loads: the plugin log shows entries 0, 17, 67 and 234 registered. The shared
  mod always uses it.

`[vanilla]` maps entry numbers to the CRC32 of the vanilla entry, for example `82 = 0x1234abcd`. `--patch` writes
it into the shipped `edits.toml`. A recipe that already has a `[vanilla]` table must match the archive.

### Movesets

The ops of a `[moveset]` run in this order: `copy_records`, `copy_move`, `add_record`, each `set` in file order,
then each `delete` in file order. So a `set` can change copied records, and a `delete` matches the records as the
`set` blocks leave them.

`[[moveset.copy_records]]` goes through sections 1 to 6, 9 and 12 to 17. It keys on word 0, except in section 4,
which keys on word 1. It does not copy into sections 0, 7, 8, 10 and 11. Section 0 is the character's skill table,
`{action, skill, 0, linked action}`. Change it with `set`.

`[[moveset.add_record]]` inserts one record written in the recipe, before the first record with a larger key.
Without `append`, it refuses a key that the section already has. In section 7, the record goes after the last record whose word 2 (the
target slot) is not larger. Its word 0 must be unused.

```toml
[[moveset.add_record]]
section = 3
words = [0x3cf1, 0, 0xa2a, 0x42340000, 1, 0, 0, 0]
```

With `append = true`, a record whose key the section already has goes after that key's last record. Word 1 must
differ from every existing record of that key, because it is the per-move row index in sections 2, 3 and 9. Only
sections keyed on word 0 take `append`. This adds a second fire to a move that already fires something:

```toml
[[moveset.add_record]]
section = 3
words = [0x2580, 1, 0x25bc, 0x41d00000, 1, 0, 0, 0]
append = true
```

`[[moveset.delete]]` deletes every record of `section` that matches `where`, with the same matching as `set`. It
works in every section with fixed-size records, which is every section but 8 and 11. The section's record count
drops by the number deleted, and the sections after it move up, with their offsets rewritten. Nothing else in the
payload changes. A `where`
that matches nothing, or an empty `where`, refuses the recipe.

Records elsewhere that name a deleted record do not change, such as a section 7 row that targets a deleted slot.
Delete or repoint them too, or the link check reports them. Section 0 has no substitute for a delete. A slot left
with linked move `0x5d7` ("no move") where vanilla never has one fails the link check. The game crashes on the null
action record it calls.

`[[moveset.copy_move]]` copies every record of move `from` under the new move id `to`, in the sections that
`copy_records` goes through. The key word becomes `to` (word 0, or word 1 in section 4). With `head = true`,
section 1 word 13 also becomes `to` where it was `from`. That word is the head move id that follow-on parts name.
`from_entry` takes the move from another moveset, and defaults to the moveset being built.

`skip` leaves out the copied records that match. `set` changes words of the copied records that match, after the
key is rewritten, and never touches the original move. Each `skip` and `set` must match at least one copied
record. A `to` that the moveset already keys on is refused. Other records that name `from` do not change: a
section 0 slot, a section 17 partner row, or a section 3 row of another move. Point them at `to` with
`[[moveset.set]]` or `[[moveset.add_record]]`.

```toml
[[moveset.copy_move]]
from = 0x62962
to = 0x6296b
head = true
skip = [{ section = 3, where = { w1 = [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] } }]
set = [{ section = 3, where = { w2 = 0x62962 }, set = { w2 = 0x6296c } }]
```

`[[extra_moveset]]` changes a second moveset entry in the same recipe. It takes the same blocks as `[moveset]`
and no `register_on`, and it needs a `[moveset]`. It is for a move split across two movesets, such as Robin's
(entry 74) and her partner's (entry 164).

In the layouts that ship whole entries, the character's mod ships it as `entryN.bin`, plus a readable
`entryN.lua`. `mod.lua` registers it on the `[moveset]` characters with
`moveset_patcher.moveset({ payload_hex = ..., target_entry = N })`. The plugin takes `target_entry` before the
character's own entry and keeps one patch per entry, so one mod can register two entries. The code is
`resolve_entry` in `plugins/oppw4_modkit/src/lua.rs` and `set_entry_patch` in `plugins/oppw4_modkit/src/state.rs`.
With `--patch`, the extra moveset goes into `edits.toml` like the rest.

```toml
[[extra_moveset]]
entry = 164

[[extra_moveset.copy_move]]
from = 0x62962
to = 0x6296b
```

### Shared tables

`shared.register_on` names the characters whose Lua registration carries the `[shared]` edits. Every shared edit
needs it except `stage_level`, `script_block` and `script_set`. `form_group` adds its row after the last row of
its group, in mod id order, and skips a row that is already there.

#### Attacks and hits: entries 59 to 64

Entry 64 is 6,523 rows of 96 bytes after a 16-byte header whose first word is the row count. Word 0 of each row is
a move id. `view` does not show entry 64, but `dump <archive> 64 --format hex` does.

Entry 59 is 10,000 rows of 192 bytes after the same kind of header. Word 0 is an attack id, and each id has one
row. Word 8 is the entry 64 row of the object's hit, and word 10 is the scale its damage is multiplied by. Several
characters' movesets can reach one entry 59 row (shared hit sparks, guards). A change to that row changes it for
every character that fires it. `attack_set` does not check this, so check who fires an id before you edit it.

Entry 60 is 8,534 rows of 48 bytes after the same kind of header: `{attack, index, 0, launched id, ...}`. An attack
with several rows has them next to each other, sorted by word 0 but not by word 1.

The game code (addresses in OPPW4.exe) and the vanilla data show how each table is keyed:

| Entry | Row | Keyed by | Read by |
|---|---|---|---|
| 59 | 192 B | the attack id, unique | walks that stop at the first larger key, for example `0x1411afac0` |
| 60, 61, 62 | 48, 16, 16 B | the attack id (an entry 59 id), with several rows per attack next to each other | `0x1415e0220`: for each entry 59 row, the first row with its id and the run after it |
| 63 | 48 B | the id that word 9 of an entry 59 row names, unique | `0x1415e09a0`, a sorted walk stopping at `0x1415e0a3c` |
| 64 | 96 B | the id that word 8 of an entry 59 row names, unique | sorted walks, for example `0x141391198` |

`[[shared.row_copy]]` copies the vanilla rows whose word 0 is `from`, writes `to` into word 0, and applies `set` to
each copy. It inserts them before the first row with a larger key. The header count grows by the number of rows
added. Entries 59, 63 and 64 copy exactly one row. Entries 60, 61 and 62 copy every row of `from`, in table order.

With `children = true` on an entry 59 copy, the attack's rows in entries 60, 61 and 62 are also copied under `to`,
unchanged apart from the key. A table with no rows for `from` is skipped. `set` applies to the entry 59 row only.
Entries 63 and 64 are not copied. Unless `set` changes them, the new row keeps the source's words 8 and 9, so it
shares the source's entry 63 and 64 rows. To give the copy its own hit, copy the entry 64 row too, and set word 8 of the entry 59 copy to it.

The tables must stay sorted, because the game finds a row by walking from the start to the first larger key. A
`to` that the table already has is refused. The copy comes from vanilla, so an `attack_set` or `hit_bits` on
`from` in the same build does not reach it. `attack_set` and `hit_bits` look rows up in vanilla, so they cannot
name a `to`. Put the copy's changes in its own `set`. The game reads entry 60 rows only for attacks that have an
entry 59 row. So `build` warns about entry 60, 61 or 62 rows added without one.

To change a shared row for one character, copy the row under a new id with `row_copy`, and change the copy. Then
point that character's section 2 or 3 row at the new id with `[[moveset.set]]`.

`[[shared.row_add]]` adds one row, written word by word in the recipe. `words` must have the entry's row length, and
another length is refused. The lengths are 48 words for entry 59, 12 for 60, 4 for 61 and 62, 12 for 63 and 24 for
64.

Entries 59, 63 and 64 are keyed by word 0 alone. They refuse a key they already have, from vanilla or from an
earlier recipe in the build. Entries 60, 61 and 62 keep several rows per key. The new row goes after the last row
with the same word 0. A new key goes before the first row with a larger key. Entry 60 refuses a row whose
(word 0, word 1) pair it already has, because word 1 is the launch index. The header count grows by one per row.
`row_add` reaches keys that the table already has, which `row_copy` cannot. Use it for a second launch under an
existing attack, as in the example at the top.

#### Skills: entries 19 and 50

The equippable passives are two shared tables, separate from entry 0 (the specials). Entry 19 is 101 rows of
`0x74` bytes with no header, and row *n* is skill *n*. Entry 50 is a 16-byte header, then 250 rows of `0x20`
bytes. A skill's `effect` word is the entry 50 row that holds its values. Each row holds two five-level columns of
`u16`: set A at `+0x00` and set B at `+0x10`. The two halves of a skill's description use them. Skill 3's Break
Gauge is set A. `0xffff` in `effect` means that the skill has no values row.

`[[shared.skill_row_set]]` writes named fields of one entry 19 row. The key is `skill`, the row number 0 to 100.

| Field | Offset | Width | Meaning |
|---|---|---|---|
| `id` | `+0x00` | `u16` | the skill id: the row number on the implemented rows, `0` on the dummy rows (`58`, `59`, `75` to `100` in vanilla) |
| `effect` | `+0x06` | `u16` | the entry 50 row, or `0xffff` |
| `slot_cost` | `+0x09` | `u8` | skill slots the skill takes, summed and capped at 15 |
| `gate` | `+0x0b` | `u8` | `1` on every implemented row, `0xff` on every unimplemented one. The code skips a row above 4. |

`[[shared.effect_set]]` writes named cells of one entry 50 row. Name the row with `row` (0 to 249), or with
`skill = N`, which reads the `effect` word of entry 19 row *N*. A block takes `row` or `skill`, not both. A skill
whose `effect` word is `0xffff` is refused.

| Cell | Offset | Width | Cell | Offset | Width |
|---|---|---|---|---|---|
| `a0` | `+0x00` | `u16` | `b0` | `+0x10` | `u16` |
| `a1` | `+0x02` | `u16` | `b1` | `+0x12` | `u16` |
| `a2` | `+0x04` | `u16` | `b2` | `+0x14` | `u16` |
| `a3` | `+0x06` | `u16` | `b3` | `+0x16` | `u16` |
| `a4` | `+0x08` | `u16` | `b4` | `+0x18` | `u16` |

`build` checks every value against its field width. A row, cell or value out of range refuses the recipe, and the
message names the entry, the row and the field.

Vanilla skill 41 "Captain's Wisdom" has effect row 185 (payload `0x10 + 185*0x20 = 0x1730`), set A
`166, 333, 833, 916, 1000` and set B all zero. This sets its level 0 value to 999 and changes two bytes of entry 50.
It is `tests/fixtures/skill41_captains_wisdom.toml`:

```toml
[[shared.effect_set]]
skill = 41
set = { a0 = 999 }
```

#### Fixed-row tables: entry 40

Entry 40 holds the character types: a 16-byte header whose first word is the row count (`200`), then 200 rows of
`0x90` bytes, one per moveset index. The type is a `u16` at `+0x5e` of the row: `0` Power, `1` Speed,
`2` Technique, `3` Sky. The row order and the field come from a game-side report outside this repository. Hancock
is row 10. Her vanilla type is `2` (Technique), at payload offset `0x10 + 10*0x90 + 0x5e = 0x60e`.

`[[shared.cell_set]]` writes one value of `width` bytes (`1`, `2` or `4`) at byte offset `field` of `row`. `field`
is the `+0x..` offset printed in the notes, so it needs no word alignment. `cell_set` reads the header size, row
stride and row count of each entry it supports from a small table in `src/tables.rs`. Entry 40 is the only entry
there (`header 0x10`, stride `0x90`, 200 rows). Before it builds anything, `build` checks `row`, `field` and
`width` against that layout, and `value` against `width`:

| Refused | Error mentions |
|---|---|
| `row = 200` on entry 40 | `row 200 is out of range; rows are 0..199` |
| `field = 0x8f`, `width = 2` | `field 0x8f width 2 is past the row's 0x90 bytes` |
| `width = 3` | `width 3 is not 1, 2 or 4` |
| `value = 0x10000`, `width = 2` | `value 0x10000 does not fit in 2 bytes` |
| `entry = 68` to `267` | `entry 68 is a moveset (entries 68 to 267)` |
| an entry that another op owns (0, 17, 19, 50, 59 to 64, 67) | `entry 19 is written by [[shared.skill_row_set]]` |

The result is a whole-entry payload that takes the same path as the other shared tables. `--single` ships it as
`entry40.lua` and in `mod.lua`. `--patch` ships the `cell_set` block in `edits.toml` with the entry 40 CRC. The
default layout turns it into a `[[row]]` replace on table 40 in the mod's own `edits.toml`.

This sets Hancock's type to Power (payload byte `0x60e`: `2 -> 0`) and changes no other byte of entry 40:

```toml
[[shared.cell_set]]
entry = 40
row = 10
field = 0x5e
width = 2
value = 0
```

#### Costumes: entry 3

Entry 3 holds the actors' costume lists and the 704 costume (variant) records. Row offsets here are positions in
the entry. The game's copy of an actor row starts 0x10 bytes earlier, so the warning's row `+0x4c` is `+0x3c`
here. A `[[shared.costume_add]]` block writes these bytes and no others (payload offsets):

| Write | Offset | Brook (New World), actor 59, slot 1 |
|---|---|---|
| list position `slot` (`u16` variant) | `actor*0x44 + 0x18 + 2*slot` | `0xfc6`: `ff ff -> 1d 00` |
| the actor's count (`u16`) | `actor*0x44 + 0x38` | `0xfe4`: `01 00 -> 02 00` |
| the variant's flags byte, OR'd with `flags` | `0xdb74 + variant*0x20 + 0x14` | `0xdf28`: `01 -> 05` |
| optional `rec02`, `rec04`, `preview`, `rec08` (`u16`) | `0xdb74 + variant*0x20 + 0x02/0x04/0x06/0x08` | `preview = 8`: `0xdf1a`: `ff ff -> 08 00` |

Offered costumes borrowed from another row carry that row's actor in `+0x02`, `+0x04`, `+0x06` and `+0x08`. Usopp's
18 and 20 hold `3 3 3 3`, and variant 412 holds `59 59 59 59`. Two blocks of one recipe that set one field to two
values are refused.

A recipe's blocks apply in order to the row as built so far. The count is written as the number of filled list
positions after them, and is never incremented. Each block prints a report line such as
`brook_costume_add: entry 3 actor 59 variant 29 slot 1 flags 0x05 count 2`. The line ends `, already at slot N`
when the variant was listed before the block. At load, `build::apply` returns each applied block in
`Applied.costumes` (actor, category, slot and that line), and the plugin unlocks those slots.

| Refused | Error mentions |
|---|---|
| `variant = 0x2c0` or more | `variant 704 is out of range; variants are 0..703` |
| `slot = 14` or more | `slot 14 is past the list's 14 positions` |
| `slot = 4` to `13` (the menu shows four) | `the costume menu shows slots 0 to 3 only` |
| no `slot`, and the first empty position is 4 or later, or there is none | `the first empty slot is 7, ...` / `positions are full` |
| no `slot`, and the variant is already listed | `already lists variant 412 at slot 0; a second copy needs an explicit slot` |
| `slot` names a filled position | `slot 0 already holds variant 412` |
| `flags` without bit 0 or bit 2 | `flags 0x01 needs bits 0 and 2` |
| `character` names another actor or no known one | `character "Sanji (New World)" is actor 55` |
| two blocks of one recipe on one `(actor, slot)` | `actor 59 slot 1 is named twice` |
| the actor's category (row `+0x06`) above `0x67` | `its category 65535 is above 0x67` |
| the actor's count above its filled positions (actor 500) | `its count 16 is more than its 14 filled list positions` |
| the default layout | `has no [[row]] form (entry 3 is not a row table); build it with --patch` |

An actor whose row `+0x3c` is not zero, or whose category flags lack bit 0, gets a `warning:` line and no refusal.
The costume prompt skips such rows. Actor 8, Brook, is one.

### Settings: `[[setting]]`

A `[[setting]]` is a value that the user picks after the mod is built: a whole number from `min` to `max`, or
true/false. A true/false setting has `true` or `false` as its `default`, and takes no `min` or `max`. A number
setting needs both, with the default between them. `level = { setting = "name" }` in `[[shared.stage_level]]` takes
a number setting's value, and `when` on any edit block reads either kind. The plugin reads settings at load, so a
recipe with settings builds with `--patch` only. `edits.toml` keeps the `[[setting]]` blocks as written.

At load, the plugin reads `settings.toml` from the mod folder, next to `edits.toml`. When the file is not there,
the plugin writes it with every default and a comment for each setting. A zip mod gets the defaults and no file. A
new value takes effect after a relaunch:

```
# Settings for Stage levels: every stage at one enemy level. Change a value, save, and relaunch the game.

# Enemy level of every stage
# 1 to 30, default 20
level = 20
```

A missing value keeps its default. A value that is not a whole number from `min` to `max` keeps that setting's
default. So does a value other than `true` or `false` for a true/false setting. A file that does not parse
keeps every setting's default. The edits stay in all of these cases. The plugin log has one
`settings mod=... recipe=...:` line for each problem, and one with the values in use. The plugin logs and ignores a
name that is not a setting.

Launch options override the file for every launch that has them, and the plugin never writes them to the file.
In Steam's launch options, `%command% level=25` sets `level` from the command line. `%command% stage_levels.level=25`
sets it for that mod only, and `level=25 %command%` sets it from an environment variable. A `mod_id.name=` word
beats a `name=` word, which beats the environment. A bare name applies to every loaded mod with that setting. Each
override logs a line such as `level=25 from launch options (command line)`. The plugin logs a bad value and keeps
the file value. It ignores words that name no setting.

### Switching a block: `when`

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
with another block or get the mod refused. A block without `when` always applies. A `copy_move.set` goes with its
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

### Stage levels: `[[shared.stage_level]]`

Entry 6 holds one 0xdc-byte record per mission from 0x78 (250 missions), and 61 page records of 0x58 bytes at its
end. The four `u16` level rows, Easy to Super Hard, are at mission record `+0x5c` and page record `+0x32`. A page
whose `u16` at `+0x30` is `0xffff` is unused.

The shown level is row + 1, and row 30 is a 9999 sentinel. So `level` is 1 to 30, and the block writes
`level - 1` to every selected mission and page. It writes the columns that `difficulties` lists (0 Easy to
3 Super Hard), or all four when `difficulties` is left out. The parser refuses an empty `difficulties` list, a
value above 3 and a column listed twice. It also refuses a `level` that could fall outside 1 to 30, from a number
or from a setting's `min` and `max`.

`missions` and `pages` are `"all"` or a list. `skip` goes only with `missions = "all"`, and a block must name some
missions or pages. The block needs no `shared.register_on`. Its report line is
`stage_levels: entry 6 stage level 20 (row 19): 160 missions, 46 pages, 4 difficulties`, with
`difficulties [1, 3]` when the block lists some. Two recipes that write one row with different levels conflict at
build, and at load the later mod wins.

### Stage scripts: `[[shared.script_block]]` and `[[shared.script_set]]`

Entries 2426 to 2625 hold the stage scripts. Each is a container of six sections: `u32 section_count` (6), then six
`(u32 offset, u32 size)` pairs, then the sections in order. Section 5 ends at the entry's end. It starts with
`u32 block_count`, then one `u32` offset per block (from the start of section 5), then the blocks. A block is
`u32 parent`, `u32 key`, two flag bytes, a `u8` condition count and a `u8` effect count. Its conditions and then
its effects follow, 32 bytes each. The modkit writes sections 0 to 4 back as it read them, and rebuilds section 5
and the section table. All 200 vanilla entries decode and re-encode byte for byte (library test `stage_script.rs`).

The plugin reads both blocks at load, so they build with `--patch` only. They need no `shared.register_on`.
`[[shared.script_set]]` sets one field of one record of a block that the vanilla entry already has, and `from` is
the field's vanilla value. `[[shared.script_block]]` blocks go after the vanilla blocks, in mod id order, then in
the order the recipe lists them. The entry is written once with all of them.

Two recipes that set one byte to different values conflict at build. The error names both recipes, the entry,
block, record, index and offset. Equal values merge. At load, the later mod wins. The parser and the build refuse
these, with a message that names the block:

- an entry outside 2426 to 2625, or an entry that does not decode
- a `block` or `index` out of range
- a record that is not 64 hex digits, or more than 255 records of one kind
- an `offset` outside 2 to 31, a `width` that is not 1, 2 or 4, or an `offset` and `width` that run past the
  32-byte record
- a `from` that differs from the vanilla field

`crates/oppw4-modkit/tests/fixtures/stage_script/hyper_l5.toml` is the level 5 recipe for the Hyper script. It
appends the start block of entries 2507 and 2547, and sets the raised and zeroed effects of both. Built with
`--patch` and applied, it writes entries 2507 and 2547 whose length and CRC-32 match the reference build
pinned in the library test `stage_script.rs`.

### Example: O. Luffy with Gear 4

`tests/fixtures/luffy_oni_gear4.toml`:

```toml
# Onigashima Luffy gets base Luffy's Gear 4 specials (Bounceman, Snakeman) in Scythe's and Gavel's places.

[mod]
id = "luffy_oni_gear4"
name = "Onigashima Luffy: Gear 4 in place of Scythe and Gavel"
creator = "acedonuts"
lua = "probe"

[moveset]
entry = 234                # O. Luffy
register_on = ["luffy"]

[[moveset.copy_records]]
from_entry = 68            # base Luffy
keys = [0x74e, 0x74f, 0x758, 0x762, 0x763, 0x73c, 0x63a92]

[[moveset.set]]            # Scythe (slot 315) plays Bounceman
section = 0
where = { w0 = 0x712 }
set = { w3 = 0x74e }

[[moveset.set]]            # Gavel (slot 419) plays Snakeman
section = 0
where = { w0 = 0x92ef0 }
set = { w3 = 0x762 }

[shared]
register_on = ["luffy_oni", "luffy"]

[[shared.form_group]]      # O. Luffy's matches load the Bounceman and Snakeman forms
group = 713
actor = 0x22e

[[shared.form_group]]
group = 713
actor = 0x22f

[[shared.skill_copy]]      # Scythe's row takes Bounceman's name, icon, cost and burst type
from = 3
to = 1664

[[shared.skill_copy]]      # Gavel's row takes Snakeman's
from = 4
to = 1666

[[shared.growth_copy]]     # Snakeman's level cap 3 on O. Luffy's growth map
from = { map = 1, skill_row = 4 }
to = { map = 61, skill_row = 1666 }
```

### Example: Mihawk, level 2 charge always

`tests/fixtures/mihawk_level2.toml`:

```toml
# Vanilla Mihawk whose charge attacks always use their level 2 variant.

[mod]
id = "mihawk_level2"
name = "Mihawk: level 2 charge always"
creator = "acedonuts"

[moveset]
entry = 82
register_on = ["mihawk"]

[[moveset.set]]            # level 2 rows (condition 0x264, no second condition) -> always (0x262)
section = 12
where = { w6 = 0x264, w7 = 0xffffffff }
set = { w6 = 0x262 }
```

## Row patches (`[[row]]`, `[[need]]`)

An `edits.toml` may carry row patches on the shared tables. At load, the plugin checks them against the player's
archive and merges them with the rows of other mods (`src/rows.rs`). `src/gamedata/tables.toml` defines the
tables, and `src/gamedata/ADDING-A-TABLE.md` says how to add one.

| Entry | Table | Key | Ops |
|---|---|---|---|
| 0 | skills | `{ w0 }`, the row number | replace |
| 3 | actors, availability flags, categories, costumes | `{ part, row }` | replace |
| 17 | growth nodes | `{ w0 }`, the node number | replace |
| 19 | skill rows | `{ row }` | replace |
| 20 | mission rewards | `{ part, row }` | replace |
| 32 | resource names | `{ block }` | name_add |
| 33 | animation names | `{ block }` | name_set |
| 39 | effect remap | none | add |
| 40 | character types | `{ row }` | replace |
| 50 | skill effects | `{ row }` | replace |
| 52 | part visibility masks | `{ w0, w1 }` | replace, add |
| 53 | attack link scales | `{ w0, w1 }` | replace |
| 54 | actor blocks (part slots) | `{ block }` | replace, slot_add |
| 56 | status definitions | `{ w0 }`, the status slot | replace, add |
| 59 | attacks | `{ w0 }` | replace, add, delete |
| 60, 61, 62 | attack launches and groups | `{ w0, w1, n }` | replace, add, delete |
| 63 | attack links | `{ w0 }` | replace, add, delete |
| 64 | hits | `{ w0 }` | replace, add, delete |
| 67 | form groups | `{ w0, w1 }` | replace, add, delete |
| 268 to 640 | per-actor state effect rows | `{ row }` | replace, add |
| 2908 | valid effects | `{ w0 }` | replace |
| 3359 | effect resources | `{ row }` | replace, add |
| 3360 | effects | `{ row }` | replace, add |
| 3364 | effect display names | `{ block = 0 }` | name_add |

```toml
[[row]]
table = 64
op = "replace"            # replace, add or delete
key = { w0 = 0x1ab9 }
was = { w1 = 0xf }        # the base value of every word set; checked at load
set = { w1 = 0x1e }

[[need]]                  # a base row the mod reads but does not write
table = 59
key = { w0 = 0x1ab9 }
was = { w8 = 0x1ab9 }
```

A replace names its row by `key`, and sets words with `set`. Each word it sets needs its base value in `was`. A
group replace may carry the whole base row in `was_row`. A delete carries the base `row`. An add carries the whole
`row`, or `copy_of = { table = N, key = { ... } }`. `copy_of` copies a base row of any rows table, keyed the way
that table is, and applies `set` to the copy. A `--patch` build pins the source table's CRC too. This appends
row 11 of entry 569 (actor 301) to Hancock's entry 278, which has 26 rows:

```toml
[[row]]
table = 278
op = "add"
key = { row = 26 }
copy_of = { table = 569, key = { row = 11 } }
```

Notes on keys and adds:

- In entries 60, 61 and 62, `n` is the place among the group's rows with that `w1`, 0 by default. An add names
  `{ w0, w1 }`.
- Entries 0 and 17 take the row number as `w0`. Entries 19, 40 and 50 have a fixed row count, so their key is the
  row number and not a word.
- Adds to entries 39, 56, 268 to 640, 3359 and 3360 go at the end. A mod appends at `row = count`, `count + 1`, ...
  in order, with no gap. Entry 56 appends at `w0 = count`.
- An add to entry 52 goes inside its `w0` group, in `w1` order. Each bit of its mask needs a slot in that model's
  entry 54 record. Other adds go in key order.
- Entry 56: the game's per-frame status keeper loops over a fixed 24 slots, so it may ignore a row 24 or later.
- Entry 20 has two parts. Part `missions` is 250 records of 0x30 bytes from `+0x0`, one per mission, with the
  `u32` reward base in `w0`. Part `keyed` is 10 records of 0x30 bytes from `0x36fc`, with the `u32` base in `w0`
  and a `u16` key in the low half of `w1`. The mode-5 reward branch takes its base from `keyed`, picked by that
  key, and falls back to record 9.
- Entries 268 to 640 have 96-byte rows. The entry is 268 + the actor type.

The block tables take `key = { block = N }`:

- `replace` on entry 54 swaps one whole block for `bytes`, the new block as hex.
- `name_set` on entry 33 renames name `index` of the block to `name`.
- `name_add` on entries 32 and 3364 appends `name` as name number `index`, which must be the block's next free
  number. Two adds in one mod on one block take the next numbers in order, with no gap.
- `slot_add` on entry 54 appends one part `name` to the record, at slot `index`, or at the lowest free slot without
  `index`. The slot must be below 64, and the record must not have that name yet.

The parts tables (entries 3 and 20) take `replace` with `key = { part = "name", row = N }` and `set`. Each word set
needs its `was`. Bytes that no part names stay as they are. `seen_in`, `also_used_by` and `reason` (from
`tools/split_tables.py`) are accepted and not read, and so is `strict` on a `[[need]]`.

At load, mods apply in mod id order, on top of the `[shared]` edits:

- A row that does not match the base refuses that mod's row patches on that table. The mod's other edits stay.
- Where two mods set one word to different values, the later mod wins, and the log prints a `later wins:` line.
  The same holds where a `[shared]` edit and a row patch set one word differently.
- Where one mod replaces a word of a row and another deletes the row, the later mod wins.
- Where two mods add different rows under one key, the earlier mod stays applied. The plugin refuses the later
  mod's row patches on that table.

### Split on write (`for`)

A replace with `for = [entries]` names one character's moveset entries. The plugin does not write it to the
vanilla row. It copies every attack that those entries fire (section 2 or 3, word 2) whose chain reaches the row,
and changes the copy. The chain is:

- the entry 59 row, and its entry 60, 61 and 62 rows
- its entry 63 row (word 9) and entry 64 row (word 8). When that word is `0xffffffff`, it is the 63 or 64 row keyed
  like the attack, copied under the attack's copy key.
- every entry 60 word 3 child, copied the same way

Copies get keys from `0x01000000 + ((fnv1a(mod id) mod 0x10000) << 8)` upward. The plugin skips any value used in
entries 59 to 64 or in a moveset entry (the `ids` rule), so a rebuild gives the same keys. Inside the copies,
entry 59 words 8 and 9 and entry 60 word 3 point at the copies. Entry 61 and 62 rows are copied as they are.
Section 2 and 3 word 2 of the listed entries then point at the copied keys. Section 1 (move ids) does not change.
Two mods that copy one row for different characters both apply. Two mods that copy one attack for the same entry
conflict.

## Tests

The library (`oppw4_modkit`) is in `crates/oppw4-modkit`. This package (`oppw4-modkit-cli`) holds the binaries and
`convert`, `dump` and `view`. Both test suites run in this workspace:

```
OPPW4_LINKDATA_A=/path/to/vanilla/LINKDATA_A.BIN cargo test -p oppw4-modkit
OPPW4_LINKDATA_A=/path/to/vanilla/LINKDATA_A.BIN OPPW4_GOLDEN_DIR=/path/to/golden cargo test -p oppw4-modkit-cli
```

`OPPW4_LINKDATA_A` is a vanilla `LINKDATA_A.BIN`. `OPPW4_GOLDEN_DIR` holds one folder per mod id, with the files
that the older Python builders made. `OPPW4_ENTRY40_BIN` names a hand-built entry 40 payload for `cell_set.rs`. A
test that needs a path it does not have prints why it was skipped and passes.

Library tests, in `crates/oppw4-modkit/tests/`:

| Test | Covers |
|---|---|
| `build.rs` | conflicts, merges and copy order, on a small made-up archive |
| `cell_set.rs` | `cell_set` in three layouts, its refusals, and the hand-built payload |
| `costume_add.rs` | `tests/fixtures/brook_costume_add.toml` on the vanilla archive |
| `delete.rs` | `[[moveset.delete]]` at build and at load |
| `golden.rs` | a recipe that puts another row into O. Luffy's Scythe row is refused |
| `new_effect.rs` | a new effect resource: entry 32, 3359 and 3360 rows |
| `part_visibility.rs` | entry 54 `slot_add` and entry 52 `add` |
| `patch.rs` | mods for another game build, or without `[vanilla]`, are refused |
| `row_add.rs` | `row_add` on the vanilla archive |
| `rows.rs` | row patches: merges, later-wins, `was` and `[[need]]` checks |
| `skills.rs` | one-cell `effect_set` and `skill_row_set` recipes |
| `split.rs` | split on write (`for`) |
| `stage_level.rs` | `[[setting]]` and `[[shared.stage_level]]` |
| `stage_script.rs` | `script_block`, `script_set` and the 200 stage scripts |
| `status_defs.rs` | entry 56 row patches |
| `tables.rs` | each table in `tables.toml` against `tests/tables/<entry>.toml` |
| `when.rs` | `when` on every block kind, and its refusals |
| `when_compare.rs` | `when` on number settings, and condition lists |

CLI tests, in `crates/oppw4-modkit-cli/tests/`:

| Test | Covers |
|---|---|
| `convert.rs` | made-up full-entry mods converted and proved, and the refusals. With `OPPW4_LINKDATA_A`, every fixture's `--single` build, converted or refused with a reason. |
| `golden.rs` | the Luffy and Mihawk fixtures built with `--single`, and the split layout, against the Python builders' mods |
| `patch.rs` | the Luffy and Mihawk fixtures built with `--patch` and applied, against the full-copy mods, the rows layout, and the refusals |

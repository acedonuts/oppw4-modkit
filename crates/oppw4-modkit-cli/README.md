# moveset-tool

Reads LINKDATA_A entries and builds moveset_patcher mods from recipe files.

```
moveset-tool dump  <LINKDATA_A.BIN> <entry> [--format bin|hex|json] [--out file] [--typed-words]
moveset-tool view  <LINKDATA_A.BIN> <0|3|17|19|50|67> [--where field=value]... [--json]
moveset-tool build --linkdata <vanilla LINKDATA_A.BIN> --out <dir> [--single|--patch|--shared-mod [--shared-id id]] [--dry-run] <recipe.toml>...
moveset-tool ids   <LINKDATA_A.BIN> [id]... [--free-from id [--count n] [--step n]]
moveset-tool convert --linkdata <vanilla LINKDATA_A.BIN> (--report | --out <dir>) [--entry n] [--register-on name] <mod dir>
```

`moveset-dump <LINKDATA_A.BIN> <entry> ...` still works and gives the same output as before, so
`dump_moveset.bat` is unchanged.

## dump

Writes one entry as JSON (default), hex or raw bytes. Movesets (18 sections) are split into records.

## view

Shows the shared tables with named fields, one line per row, or one JSON object per line with `--json`.
`--where` keeps rows whose field equals the value (decimal or `0x` hex); repeat it to combine.

```
moveset-tool view LINKDATA_A.BIN 0 --where owner=0x45
moveset-tool view LINKDATA_A.BIN 3 --where actor=59
moveset-tool view LINKDATA_A.BIN 17 --where map=61 --where skill_row=1666
moveset-tool view LINKDATA_A.BIN 19 --where row=41
moveset-tool view LINKDATA_A.BIN 50 --where row=185
moveset-tool view LINKDATA_A.BIN 67 --where group=713
```

| Entry | What it is | Fields |
|---|---|---|
| 0 | Skill table: `0x834` rows of `0x2c` bytes; per-actor default loadouts follow (not shown) | `row`, `index`, `charge`, `name_id`, `slot_index`, `slot` (derived: 310 + n below 25, 410 + n − 25 up to 49), `owner`, `owner2`, `mode`, `kind`, `form`, and unnamed `g24` … `g3a` |
| 3 | Costume lists: actor rows `0..0x2d8` of `0x44` bytes; only rows with a list or a count are shown | `actor`, `category` (row `+0x16`), `count` (the list's entry count), `prompt_off` (row `+0x4c`), `s0` … `s13` (list positions, 65535 empty) |
| 17 | Growth maps: 7191 nodes of 60 bytes from `0xa0c` | `id`, `map`, `index`, `stat`, `skill_row` (entry 0 row), `support`, `x`, `y`, `links`, `b38`, `cap` (level cap), and unnamed `n18` … `n3a` |
| 19 | Skill table (the equippable passives): 101 rows of `0x74` bytes from the payload start, no header | `row`, `id`, `effect` (the entry 50 row), `slot_cost`, `gate` (`1` implemented, `0xff` not) |
| 50 | Skill effect values: 16-byte header, then 250 rows of `0x20` bytes | `row`, `a0` … `a4` (set A, levels 0–4, `u16` at `+0x00`), `b0` … `b4` (set B at `+0x10`) |
| 67 | Form groups: 16-byte header, then `{group, actor, 0, 0}` rows | `row`, `group`, `actor`, `w2`, `w3` |

Offsets are inside the entry. The game's copy of an entry 0 row starts 0x10 bytes earlier, so the game's `+0x1c`
(slot index) is `0x0c` here. Unnamed entry 0 fields are named `g` plus their game offset, and unnamed entry 17
fields `n` plus their offset. This follows `tools/charmap.py` in the OPPW4 research project. Its notes say what is
known about each field.

## ids

Says where each id is used, or that it is free, before a recipe gives it to a new row or move. An id counts as
used if it is any word of any row of entries 59 to 64, or any word of any record of a moveset entry (68–267).
That is wider than the keys alone: a section 3 row firing attack X, or an entry 59 row naming entry 64 row X, also
uses X. A float or frame count equal to X shows up too; pick another id. `--free-from` lists the first `--count`
(default 10) unused ids from that id upward in steps of `--step` (default 1). Starting next to the id being copied
keeps the new id near its relatives (Robin's partner moves are `0x62890`–`0x629d0`); whether the game cares about
id ranges is not known.

```
moveset-tool ids LINKDATA_A.BIN 0x62962 0x6296b
moveset-tool ids LINKDATA_A.BIN --free-from 0x62962 --count 5
```

`build` runs the same check on every new id a recipe asks for (`copy_move` and `row_copy` targets) and refuses one
the vanilla archive already uses. The load-time `apply` does not scan the whole archive; it still refuses an id the
edited moveset or table already has.

## build

`build` turns recipes into mods. Every edit reads the vanilla archive, so pass a clean `LINKDATA_A.BIN`, not one
that a mod has already changed.

**Rows layout (default).** One mod per recipe. A recipe's `[shared]` edits are built alone on the vanilla archive
and shipped as `[[row]]` patches in that mod's own `edits.toml` (only the rows that differ from vanilla); `mod.lua`
registers the moveset and then calls `patch("edits.toml")`. A recipe with no moveset becomes a mod with only
`edits.toml`. Rows of two recipes that would conflict at load (one word set to two values, one key added twice,
a row replaced by one and deleted by the other) are refused at build time. Entry 64 bit edits (`hit_bits`) become
whole-word replaces, so two recipes setting different bits of one word conflict here. A recipe that already holds
`[[row]]` or `[[need]]` blocks is refused; ship those in an `edits.toml` as written.

**Split layout (`--shared-mod`).** One mod per recipe that changes a moveset, plus one shared mod
(`oppw4_shared_tables`, or `--shared-id`) that carries entries 0, 17, 59–64 and 67 with every recipe's edits merged.
Only entries that some recipe changes are shipped. The shared mod exists because two mods that each ship their
own entry 0 would overwrite each other: in this SDK's LINKDATA code a second whole-entry replacement from the same
plugin replaces the first (`sdk/plugins/linkdata/src/linkdata/state/edits.rs`), and every Lua mod goes through
the one moveset patcher. That is read from the code, not tested in the game.

**Single layout (`--single`).** One recipe becomes one self-contained mod: the moveset and the shared tables in
one `mod.lua`. This is the layout of the mods built by the older Python scripts, and the golden tests use it.

**Patch layout (`--patch`).** One mod per recipe that ships only its edits, no game data: `mod.lua` calls
`require("moveset_patcher").patch("edits.toml")`, and `edits.toml` is the recipe plus a `[vanilla]` table with the
CRC32 of every vanilla entry it reads. It needs the moveset_patcher built from the `moveset-patcher-edits` branch of
`oppw4-patcher`, which runs this crate's `build::apply` on the player's own `LINKDATA_A.BIN` at the first open:

- A mod whose `[vanilla]` CRCs differ from the player's archive is skipped whole and the log says which entry
  (a different game build). A mod without `[vanilla]` is skipped too.
- A mod that fails on its own is skipped; two mods that conflict (the cases under "What `build` refuses") are both
  skipped. Every other mod still applies, merged as `build` merges them.

Install either the split mods, a single mod or a patch mod for a recipe, never two of them: they change the same
entries.

### What `build` refuses

- Two recipes that write the same byte of entry 0, 17, 19 or 50 with different values. The error names both
  recipes, the edits and the byte. Edits that agree, or touch different bytes of the same row, are merged.
- Two recipes that write one `cell_set` cell (entry 40) with different values. The error names both recipes,
  their row and field, and the first byte they disagree on. Equal values are merged.
- Two recipes whose `costume_add` blocks write one byte of entry 3 with different values: a list position, an
  actor's count or a variant's flags byte. Equal values are merged.
- Two recipes whose `costume_add` blocks leave one actor's costume list different, even on disjoint slots: each
  counts against vanilla, so one count byte cannot cover both.
- One recipe that sets a bit of entry 64 and another that clears it. Bits that agree, or different bits of one
  word, are merged.
- Two recipes that set one word of an entry 59 row to different values.
- Two recipes that replace the same moveset entry.
- Two recipes that add different rows under one new key with `row_copy`. Identical rows are merged.
- A `row_copy` or `copy_move` whose new id the vanilla archive already uses (see `ids`), whose source has no
  rows, or a `skip` or `set` in a `copy_move` that matches no copied record.
- A moveset `set` that matches no record, a `copy_records` key the target already has, a growth node lookup
  that does not find exactly one node, an entry 64 move id or entry 59 attack id that is not on exactly one row, a field name the table
  does not have, and unknown keys in a recipe.

Entry 67 rows are added after the last row of their group, in mod id order. A row that is already there is
skipped.

### Output

For each mod, `build` writes `<out>/<mod id>/` with:

- `mod.toml`
- `mod.lua`
- `<mod id>.lua` and `<mod id>.bin`: the moveset payload, if the recipe has a `[moveset]`
- `entry0.lua`, `entry17.lua`, `entry19.lua`, `entry50.lua`, `entry59.lua` … `entry64.lua`, `entry67.lua`: each shipped shared table as `return "<hex>"`; a `cell_set` on another fixed-row table (currently only entry 40) ships its own
  `entry40.lua` here. The hex is also
  inside `mod.lua`, which is what the loader reads.

With `--patch`, each mod folder holds `mod.toml`, `mod.lua` and `edits.toml` only.

`--dry-run` prints the report and the mods it would write.

## convert

`convert` turns a full-entry mod folder into an edits-only mod, the layout `build --patch` writes. It reads what the
mod hands moveset_patcher: the moveset Lua table loaded by `moveset_patcher.moveset_file(...)` (built into bytes
the way the patcher's `payload.rs` builds it), the `payload_hex` strings in `mod.lua` with their `target_entry`, and
the `[[row]]` / `[[need]]` blocks of an `edits.toml` the mod already passes to `patch()`. The moveset's entry is the
payload's `entry` field; `--entry` overrides it. `register_on` is the first `character.find("...")` name in
`mod.lua`; `--register-on` overrides it. A `<name>.bin` or `entryN.lua` that differs from what the patcher reads is
noted, not used.

```
moveset-tool convert --linkdata LINKDATA_A.BIN --report mods/my_mod
moveset-tool convert --linkdata LINKDATA_A.BIN --out out/my_mod mods/my_mod
```

`--report` lists, per moveset section, the records added, deleted, changed and moved against vanilla, the ops it
would use, and every change it cannot write. It writes nothing.

**What it emits.** `--out <dir>` gets `mod.lua` (the `--patch` one), the input's `mod.toml` as written, and
`edits.toml`: `[mod]`, a `[moveset]` with `copy_records`, `add_record` and `set` blocks, `[[row]]` blocks for each
shared table the mod replaces whole (the rows layout's diff), the input's own `[[row]]` blocks as written, and the
`[vanilla]` CRCs that `--patch` writes (the entries the recipe reads; row tables are checked by their `was` and
`row` words instead). One `edits.toml` holds `[moveset]` and `[[row]]` together: `apply` refuses only a row table
that a `[shared]` edit also rebuilds. Other files of the input (skins, textures) are listed and not carried.

- `copy_records`: added records of a key the target moveset lacks, when they equal, section by section, every
  record of that key in one other vanilla moveset.
- `add_record`: every other added record, in the mod's order; `append = true` when the key is already there.
- `set`: each changed record, by position, after the adds. The `where` starts at the key word and grows one word
  at a time until it matches exactly the records meant, checked on the table as the earlier ops leave it. A set
  whose new words are another pending set's old words runs after it, so a record that takes its neighbour's words
  is not hit twice.

When the plain alignment finds deleted records but the section did not shrink, records are paired by position
instead (or by key, when records were added): the mod rewrote them in place, key words included. `--report`
marks such sections "paired by position".

**What it refuses.** Only ops that the library's `build::apply` accepts are emitted. Nothing is
written when one change cannot be expressed, and each one is printed with its entry, section, record and reason:

- a deleted record, or one moved to another place (no op removes or moves a record);
- an added record in section 10 (`add_record` takes sections 0, 7 and the keyed sections);
- an added record under a key the section already has when the section is not keyed on word 0, or with the same
  word 1 as a record of that key (`add_record` refuses both);
- a change to one of several identical records that a `set` cannot tell apart, or a cycle of changes that trade
  words (a swap);
- bytes outside the records: header words 1-3, the bytes after the records, a section without fixed records, or a
  record count that does not fit the section;
- a shared table that takes no row patches (entry 3, for example), or a row change the rows diff cannot carry.

**The proof.** Every conversion runs `build::apply` on the emitted `edits.toml` and the vanilla archive and
compares every entry it gives with the entries the original mod gives (its payloads, plus its own row patches
applied to vanilla); an entry one side lacks counts as vanilla. A refusal by `apply` or one differing byte fails
the command with the entry and offset, and no mod is written.

## apply

`apply` runs the load-time `build::apply` the plugin runs on the `edits.toml` files of the installed mods, prints
the log the plugin writes (`build::log_lines`: per mod in id order, every edit written, every refusal with its
reason, every later-wins override, then a summary line), and with `--out` writes `entryN.bin` for every entry that
differs from vanilla. It exits 1 when a mod is refused.

```
oppw4-modkit apply --linkdata LINKDATA_A.BIN --out out/applied mods/my_mod/edits.toml
```

A mod with `[[setting]]` blocks takes its values from the `settings.toml` next to its `edits.toml`, as the plugin
does; without that file the defaults apply. Then `--set name=value` (repeatable) and the environment override them
the way launch options do in the plugin: `--set mod_id.name=value` beats `--set name=value`, which beats an
environment variable named after the setting, and `mod_id` is the name of the folder holding `edits.toml`. It prints
any override lines and `<id>: settings name=value ...`, then one `<id>: <kind> block switched off: ...` line for each
block a setting's `when` turns off, before the log. Those blocks are left out of the apply. A mod with nothing left
to apply prints `<id>: nothing left to apply` and is skipped.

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
rec08 = 8                     #   +0x08; only +0x06's role is settled
```

Entry 64 is 6,523 rows of 96 bytes after a 16-byte header whose first word is the row count. Word 0 of each row
is a move id. `view` does not show it; `dump <archive> 64 --format hex` does.

Entry 59 is 10,000 rows of 192 bytes after the same kind of header; word 0 is an attack id, and each id has one
row. Word 8 is the entry 64 row of the object's hit, word 10 the scale its damage is multiplied by. Entry 59 rows
can be reached by several characters' movesets (shared hit sparks, guards), so a change to one is a change for
everyone who fires it. `attack_set` does not check that; check who fires an id before editing it.

Entry 60 is 8,534 rows of 48 bytes after the same kind of header: `{attack, index, 0, launched id, ...}`. An attack
with several rows has them next to each other, sorted by word 0 but not by word 1.

`[[shared.row_copy]]` adds rows to entries 59 to 64. It copies the vanilla rows whose word 0 is `from`, writes
`to` into word 0, applies `set` to each, and inserts them before the first row with a larger key; the header count
grows by the number of rows added. Entries 59, 63 and 64 copy exactly one row; entries 60, 61 and 62 copy every row
of `from` in table order.

How each table is keyed, from the game code (addresses in OPPW4.exe) and the vanilla data:

| Entry | Row | Keyed by | Read by |
|---|---|---|---|
| 59 | 192 B | the attack id; unique | walks that stop at the first larger key, e.g. `0x1411afac0` |
| 60, 61, 62 | 48, 16, 16 B | the attack id (an entry 59 id); several rows per attack, next to each other | `0x1415e0220`: for each entry 59 row, the first row with its id and the run after it |
| 63 | 48 B | the id an entry 59 row's word 9 names; unique | `0x1415e09a0`, sorted walk stopping at `0x1415e0a3c` |
| 64 | 96 B | the id an entry 59 row's word 8 names; unique | sorted walks, e.g. `0x141391198` |

With `children = true` on an entry 59 copy, the attack's rows in entries 60, 61 and 62 are copied under `to` as
well, unchanged apart from the key; a table with no rows for `from` is skipped. `set` applies to the entry 59 row
only. Entries 63 and 64 are not copied: the new row keeps the source's words 8 and 9 and so shares its entry 63 and
64 rows. To give the copy its own hit, copy the entry 64 row too and set word 8 of the entry 59 copy to it. The tables must stay sorted: the game finds a row by walking from the start and stopping at the first
larger key. A `to` the table already has is refused. The copy is taken from vanilla, so an `attack_set` or `hit_bits`
on `from` in the same build does not reach it, and `attack_set` and `hit_bits` cannot name a `to` (they look rows up
in vanilla): put the copy's changes in its own `set`. The game reads entry 60 rows only for attacks that have an
entry 59 row, so `build` warns about entry 60, 61 or 62 rows added without one.

Use `row_copy` to change a shared row for one character: copy the row under a new id, change the copy, and point
that character's section 2 or 3 row at the new id with `[[moveset.set]]`.

`[[shared.row_add]]` adds one row written in the recipe, word by word, to entries 59 to 64. `words` must have
that entry's row length: 48 words for entry 59, 12 for 60, 4 for 61 and 62, 12 for 63 and 24 for 64; another
length is refused. Entries 59, 63 and 64 are keyed by word 0 alone, so a key the table already has is refused,
whether it is in vanilla or came from an earlier recipe in the build. Entries 60, 61 and 62 keep several rows
per key: the new row goes after the last existing row with the same word 0, keeping same-key rows next to each
other, and a new key goes before the first row with a larger key. Entry 60 refuses a row whose (word 0, word 1)
pair the table already has, because word 1 is the launch index. The header count grows by one per row. `row_add`
reaches keys the table already has, which `row_copy` cannot; use it for a second launch under an existing attack,
as in the example above.

`[[moveset.add_record]]` inserts one new record written in the recipe, before the first record with a larger key;
a key the section already has is refused:

```toml
[[moveset.add_record]]
section = 3
words = [0x3cf1, 0, 0xa2a, 0x42340000, 1, 0, 0, 0]
```

With `append = true`, a record whose key the section already has is added after that key's last record. Word 1
must differ from every existing record of that key (it is the per-move row index in sections 2, 3 and 9), and only
sections keyed on word 0 take it. This adds a second fire to a move that already fires something:

```toml
[[moveset.add_record]]
section = 3
words = [0x2580, 1, 0x25bc, 0x41d00000, 1, 0, 0, 0]
append = true
```

`[[moveset.delete]]` removes every record of `section` that matches `where` (the same matching as `set`), in any
section with fixed-size records (all but 8 and 11). The section's record count drops by the number removed and
the sections after it move up; nothing else in the payload changes. A `where` that matches nothing, or an empty
`where`, refuses the recipe. Records elsewhere that name the deleted one (a section 7 row targeting a deleted
slot) are not changed; delete or repoint them too, or the link check reports them. Section 0 has no delete
substitute: a slot left with linked move 0x5d7 ("no move") where vanilla never has one fails the link check,
because the game crashes on the null action record it calls.

```toml
[[moveset.delete]]
section = 0
where = { w0 = 0x2cd8, w1 = 0x156 }
```

`[vanilla]` maps entry numbers to the CRC32 of the vanilla entry, for example `82 = 0x1234abcd`. `--patch` writes it
into the shipped `edits.toml`; a recipe that already has it must match the archive.

`[[moveset.copy_move]]` copies every record of move `from` under the new move id `to`, in the sections
`copy_records` goes through. The key word becomes `to` (word 0, or word 1 in section 4). With `head = true`,
section 1 word 13, the head move id that follow-on parts name, becomes `to` where it was `from`. `from_entry` takes
the move from another moveset; it defaults to the one being built. `skip` leaves out copied records that match;
`set` changes words of the copied records that match, after the key is rewritten, and never touches the original
move. Each `skip` and `set` must match at least one copied record. A `to` the moveset already keys on is refused.
Other records that name `from` (a section 0 slot, a section 17 partner row, a section 3 row of another move) are
not changed; point them at `to` with `[[moveset.set]]` or `[[moveset.add_record]]`.

```toml
[[moveset.copy_move]]
from = 0x62962
to = 0x6296b
head = true
skip = [{ section = 3, where = { w1 = [4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14] } }]
set = [{ section = 3, where = { w2 = 0x62962 }, set = { w2 = 0x6296c } }]
```

`[[extra_moveset]]` changes a second moveset entry in the same recipe, with the same blocks as `[moveset]` and no
`register_on`. It is for a move split across two movesets, such as Robin's (entry 74) and her partner's (entry 164).
In the split and single layouts the character's mod ships it as `entryN.bin` (and `entryN.lua`, readable), and
`mod.lua` registers it on the `[moveset]` characters with
`moveset_patcher.moveset({ payload_hex = ..., target_entry = N })`. The full-entry moveset_patcher takes
`target_entry` before the character's own entry and keeps one patch per entry, so one mod can register two entries
(`plugins/moveset_patcher/src/lua.rs` `resolve_entry` and `state.rs` `set_entry_patch` in oppw4-patcher commit
`aabff21`). With `--patch` it goes into `edits.toml` like the rest.

```toml
[[extra_moveset]]
entry = 164

[[extra_moveset.copy_move]]
from = 0x62962
to = 0x6296b
```

Within a moveset, `copy_records` runs first, then `copy_move`, then `add_record`, then each `set` in file order,
then each `delete` in file order, so a `set` can change copied records and a `delete` matches the records as the
`set` blocks leave them. `copy_records` goes through sections 1–6, 9 and 12–17. It keys on word 0, except section 4, which keys
on word 1. Sections 0, 7, 8, 10 and 11 are not copied into. Section 0 is the character's skill table
`{action, skill, 0, linked action}`. Change it with `set`.

`lua` picks the shape of the generated `mod.lua`:

- `direct`: `character.find(name):replace_movesets(moveset_patcher.moveset_file(...))` on one character.
  This is the form the moveset mods from the launcher's mod browser use. In a `--single` mod that also edits
  shared tables, `direct` registers them with `moveset_patcher.moveset({ payload_hex = ..., target_entry = N })`
  on `shared.register_on[0]`. That combination has not been tried in the game.
- `probe`: a `register` helper that tries each known moveset_patcher call form on each character in turn. The
  O. Luffy mod was written this way and is known to load: the patcher log shows entries 0, 17, 67 and 234
  registered. The shared mod always uses it.

### Skills: entry 19 and entry 50

The equippable passives are two shared tables, separate from entry 0 (the specials). Entry 19 is 101 rows of
`0x74` bytes with no header; row *n* is skill *n*. Entry 50 is a 16-byte header then 250 rows of `0x20` bytes; a
skill's `effect` word is the row its values live in. Each row holds two five-level columns of `u16`: set A at
`+0x00` and set B at `+0x10`, which is what the two halves of a skill's description use (skill 3's Break Gauge is
set A). `0xffff` in `effect` means the skill has no values row.

`[[shared.skill_row_set]]` writes named fields of one entry 19 row. The key is `skill`, the row number 0–100.

| Field | Offset | Width | Meaning |
|---|---|---|---|
| `id` | `+0x00` | `u16` | the skill id; the row number on the implemented rows, `0` on the dummy rows (`58`, `59`, `75`–`100` in vanilla) |
| `effect` | `+0x06` | `u16` | the entry 50 row, or `0xffff` |
| `slot_cost` | `+0x09` | `u8` | skill slots the skill takes, summed and capped at 15 |
| `gate` | `+0x0b` | `u8` | `1` on every implemented row, `0xff` on every unimplemented one; the code skips a row above 4 |

`[[shared.effect_set]]` writes named cells of one entry 50 row. Name the row with `row` (0–249) or with
`skill = N`, which reads entry 19 row *N*'s `effect` word and refuses a skill whose word is `0xffff`.

| Cell | Offset | Width | Cell | Offset | Width |
|---|---|---|---|---|---|
| `a0` | `+0x00` | `u16` | `b0` | `+0x10` | `u16` |
| `a1` | `+0x02` | `u16` | `b1` | `+0x12` | `u16` |
| `a2` | `+0x04` | `u16` | `b2` | `+0x14` | `u16` |
| `a3` | `+0x06` | `u16` | `b3` | `+0x16` | `u16` |
| `a4` | `+0x08` | `u16` | `b4` | `+0x18` | `u16` |

Every value is range-checked against its field width, and a row, cell or value out of range refuses the recipe
with the block, key and field in the message. Both blocks are claims on bytes like `skill_set` and `growth_set`:
two recipes writing one cell with different values conflict, and agreeing or disjoint edits merge.

Vanilla skill 41 "Captain's Wisdom" has effect row 185 (payload `0x10 + 185*0x20 = 0x1730`), set A
`166, 333, 833, 916, 1000` and set B all zero. This sets its level 0 value to 999 and changes two bytes of entry 50:

```toml
[[shared.effect_set]]
skill = 41
set = { a0 = 999 }
```

`tests/fixtures/skill41_captains_wisdom.toml` is that recipe; `tests/convert.rs` converts made-up full-entry mods on the small archive and proves each round trip: a changed
record, an added record, an appended record, a shared-table row next to the moveset and a mod folder read from
Lua; a record taking its changed neighbour's words; a section 7 add; a deleted record and a swap are refused with their reason, and a row the patcher would place
elsewhere fails the proof. With `OPPW4_LINKDATA_A` set it also converts every fixture's `--single` build.

`tests/skills.rs` builds it against the vanilla
archive and checks that only those two bytes move.

### Fixed-row tables: entry 40

Entry 40 holds the character types: a 16-byte header whose first word is the row count (`200`), then 200 rows
of `0x90` bytes, one per moveset index. The type is a `u16` at `+0x5e` of the row: `0` Power, `1` Speed,
`2` Technique, `3` Sky. The row order and the field come from a game-side report, not from this repository.
Hancock is row 10, whose vanilla type is `2` (Technique) at payload offset `0x10 + 10*0x90 + 0x5e = 0x60e`.

`[[shared.cell_set]]` writes one value of `width` bytes (`1`, `2` or `4`) at byte offset `field` of `row`.
`field` is the `+0x..` offset printed in the notes, so no word alignment is needed. `cell_set` knows the
header size, row stride and row count of the entries it supports from a small table in `src/tables.rs`; the
only entry there so far is 40 (`header 0x10`, stride `0x90`, 200 rows). `row`, `field` (plus `width`) and
`width` itself are checked against that layout, and `value` against `width`, before anything is built:

| Refused | Error mentions |
|---|---|
| `row = 200` on entry 40 | `row 200 is out of range; rows are 0..199` |
| `field = 0x8f`, `width = 2` | `field 0x8f width 2 is past the row's 0x90 bytes` |
| `width = 3` | `width 3 is not 1, 2 or 4` |
| `value = 0x10000`, `width = 2` | `value 0x10000 does not fit in 2 bytes` |
| `entry = 68` … `267` | `entry 68 is a moveset (entries 68 to 267)` |
| an entry another op owns (0, 17, 19, 50, 59–64, 67) | `entry 19 is written by [[shared.skill_row_set]]` |

Like `skill_set`, `cell_set` is a claim on bytes: two recipes writing one cell with different values refuse the
build, naming both recipes, their row and field and the byte they disagree on; equal values and disjoint cells
merge. The result is a whole-entry payload through the same path as the other shared tables: `--single` ships
it as `entry40.lua` and in `mod.lua`, `--patch` ships the `cell_set` block in `edits.toml` with the entry 40
CRC, and the default layout turns it into a `[[row]]` replace on table 40 in the mod's own `edits.toml` (the
patcher's row patches support entry 40 as a fixed-row table).

This sets Hancock's type to Power (payload byte `0x60e`: `2 -> 0`) and changes no other byte of entry 40:

```toml
[[shared.cell_set]]
entry = 40
row = 10
field = 0x5e
width = 2
value = 0
```

`tests/cell_set.rs` builds it against the vanilla archive and checks that the shipped entry 40 payload equals
the vanilla one except in that cell, in `--single`, `--patch` and the default layout, and, when `OPPW4_ENTRY40_BIN` names one,
byte for byte with a hand-built entry 40 payload.

### Costumes: `[[shared.costume_add]]`

Entry 3 holds the actors' costume lists and the 704 costume (variant) records. A block writes three things and
nothing else (payload offsets):

| Write | Offset | Brook (New World), actor 59, slot 1 |
|---|---|---|
| list position `slot` (`u16` variant) | `actor*0x44 + 0x18 + 2*slot` | `0xfc6`: `ff ff -> 1d 00` |
| the actor's count (`u16`, the next row's `+0x04`) | `actor*0x44 + 0x38` | `0xfe4`: `01 00 -> 02 00` |
| the variant's flags byte, OR'd with `flags` | `0xdb74 + variant*0x20 + 0x14` | `0xdf28`: `01 -> 05` |
| optional `rec02`, `rec04`, `preview`, `rec08` (`u16`) | `0xdb74 + variant*0x20 + 0x02/0x04/0x06/0x08` | `preview = 8`: `0xdf1a`: `ff ff -> 08 00` |

Offered costumes borrowed from another row carry that row's actor in `+0x02`, `+0x04`, `+0x06` and `+0x08`
(Usopp's 18 and 20: `3 3 3 3`; variant 412: `59 59 59 59`). Two blocks of one recipe setting one field to two
values are refused; two recipes doing so conflict on the byte, like the flags.

A recipe's blocks apply in order to the row as built so far, and the count is written as the number of filled
list positions after them, never incremented. Each block prints a report line such as
`brook_costume_add: entry 3 actor 59 variant 29 slot 1 flags 0x05 count 2`, ending
`, already at slot N` when the variant was listed before the block. At load, `build::apply` returns each applied
block in `Applied.costumes` (actor, category, slot and that line); moveset_patcher unlocks those slots.

| Refused | Error mentions |
|---|---|
| `variant = 0x2c0` or more | `variant 704 is out of range; variants are 0..703` |
| `slot = 14` or more | `slot 14 is past the list's 14 positions` |
| `slot = 4` … `13` (the menu shows four) | `the costume menu shows slots 0 to 3 only` |
| no `slot` and the first empty position is 4 or later, or none | `the first empty slot is 7, …` / `positions are full` |
| no `slot` and the variant is already listed | `already lists variant 412 at slot 0; a second copy needs an explicit slot` |
| `slot` names a filled position | `slot 0 already holds variant 412` |
| `flags` without bit 0 or bit 2 | `flags 0x01 needs bits 0 and 2` |
| `character` names another actor or no known one | `character "Sanji (New World)" is actor 55` |
| two blocks of one recipe on one `(actor, slot)` | `actor 59 slot 1 is named twice` |
| the actor's category (row `+0x16`) above `0x67` | `its category 65535 is above 0x67` |
| the actor's count is above its filled positions (actor 500) | `its count 16 is more than its 14 filled list positions` |
| the default layout | `has no [[row]] form (entry 3 is not a row table); build it with --patch` |

An actor whose row `+0x4c` is non-zero or whose category flags lack bit 0 gets a `warning:` line, not a refusal:
the costume prompt skips such rows (actor 8, Brook, is one). `tests/costume_add.rs` builds
`tests/fixtures/brook_costume_add.toml` (variants 29, 29 and 412 at slots 1 to 3 of actor 59) with `--patch` and
checks the `[vanilla] 3 = 0xf08e37cb` pin and that the applied entry 3 differs from vanilla at exactly
`0xfc6`-`0xfcb`, `0xfe4`, `0xdf16`-`0xdf17`, `0xdf1a`-`0xdf1d` and `0xdf28`.

### Settings: `[[setting]]`

A `[[setting]]` is an integer from `min` to `max` that the user picks after the mod is built, or true/false when
its `default` is `true` or `false` (then it takes no `min` or `max`). A value in the recipe written
`{ setting = "name" }` takes the setting's value. Settings feed `level` (a number setting) in `[[shared.stage_level]]`,
and `when` (either kind) on any edit block. Settings are read at load, so a recipe with settings builds with `--patch` only; the other layouts refuse
it with `build this recipe with --patch`. `edits.toml` keeps the `[[setting]]` blocks as written.

At load the plugin reads `settings.toml` from the mod folder, next to `edits.toml`. When the file is not there it
writes it with every default and a comment per setting (a zip mod gets the defaults and no file). A new value
takes effect after a relaunch:

```
# Settings for Stage levels: every stage at one enemy level. Change a value, save, and relaunch the game.

# Enemy level of every stage
# 1 to 30, default 20
level = 20
```

A missing value keeps its default. A value that is not a whole number from `min` to `max` (or not `true` or
`false` for a true/false setting) keeps that setting's default, and a file that does not parse keeps every
setting's default; the edits stay either way. The plugin log has one
`settings mod=... recipe=...:` line per problem and one with the values in use. A name that is not a setting is
logged and ignored.

Launch options override the file every time the game starts with them and are never written to it. In Steam's launch options,
`%command% level=25` sets `level` from the command line (`stage_levels.level=25` sets it for that mod only), and
`level=25 %command%` sets it from an environment variable. A `mod_id.name=` word beats a `name=` word, which beats
the environment; a bare name applies to every loaded mod with that setting. Each override logs a
`level=25 from launch options (command line)` line; a bad value is logged and the file value kept, and words that
name no setting are ignored.

### Switching a block: `when`

Every edit block takes an optional `when`: each `[[shared.*]]` block, `[[row]]`, and the ops of a `[moveset]` or
`[[extra_moveset]]` (`copy_records`, `copy_move`, `copy_move.set`, `add_record`, `set` and `delete`). The `[moveset]` and
`[[extra_moveset]]` tables themselves take no `when`. It is one of:

- `true` or `false`;
- `{ setting = "name" }`, naming a true/false setting: holds when the setting is true;
  `{ setting = "name", is = false }` holds when it is false (`is = true` is the same as leaving `is` out). `is`
  goes only with a true/false setting and not with a comparison word;
- `{ setting = "name", above = N }`, naming a number setting, with exactly one of `above` (value > N), `at_least`
  (value >= N), `below` (value < N) or `at_most` (value <= N);
- a list of those conditions, `[{ setting = "level", above = 12 }, { setting = "special_training" }]`, which holds
  when every one does. A range is two conditions on one setting: `[{ setting = "level", above = 12 },
  { setting = "level", at_most = 20 }]`.

At load a block whose `when` is false is left out: it writes no bytes, and it cannot conflict
with another block or get the mod refused. A `when = false` block is still checked when the recipe is parsed, so a
typo in it (a mission out of range, a bad width) refuses the recipe. A block without `when` is always applied. A `copy_move.set` goes with its
`copy_move`.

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

A `when` that names a setting makes the recipe load-time, so it builds with `--patch` only, like any recipe with
settings. The build checks the recipe twice: with every setting at its default, and with every true/false setting
a `when` names turned on. In that pass a block whose condition reads `is = false` on such a setting is off, so it
is checked for conflicts only in the first pass, when it is on there, or at load. Number settings stay at their
defaults in that second pass, so a comparison is judged at the default value there; blocks whose comparisons exclude each other (two ranges on one setting) can write the same
bytes without a conflict, and a conflict that only happens at another value of a number setting is found at load,
not at build. Its files pin the vanilla entries of every block. A failure at the defaults fails the build. With
every setting on, a conflict between two blocks is a warning, not a failure: the build prints
`warning: with every when setting on: <conflict naming both blocks>; settings involved: <mod_id.name, ...>; the patcher refuses the mod at load when these are on together`
and goes on with the first of those settings off, so two blocks that are alternatives can ship in one recipe. The
patcher refuses the mod at load only when the user's settings turn both blocks on. Every other failure with every
setting on (an unknown entry, a missing `[vanilla]` CRC) fails the build. A fixed `when = false` block is left out of every build. Refused at parse: a `when` naming a setting that does not exist,
a plain `{ setting = "name" }` on a number setting, a comparison on a true/false setting, a condition with more than
one of `above`, `at_least`, `below` and `at_most`, and an empty list `when = []`. At load the plugin decides each block after `settings.toml` and
launch options, so `%command% special_training=true` turns the block on whenever the game starts with it. Each block switched off
by a setting logs one line, such as
`shared.stage_level block switched off: when setting special_training is false` or
`row block switched off: when setting level = 12 is not above 12` (the first condition of the list that fails).
`moveset-tool apply` decides each block the same way, with the settings file it is given.

### Stage levels: `[[shared.stage_level]]`

Entry 6 holds one 0xdc-byte record per mission from 0x78 (250 missions) and 61 0x58-byte page records at its end.
The four `u16` level rows, Easy to Super Hard, are at mission record `+0x5c` and page record `+0x32`; a page whose
`u16` at `+0x30` is `0xffff` is unused. The shown level is row + 1 and row 30 is a 9999 sentinel, so `level` is 1
to 30 and the block writes `level - 1` to every selected mission and page, on the columns `difficulties` lists (0
Easy to 3 Super Hard, all four when it is left out; an empty list, a value above 3 or a column listed twice is
refused at parse). A recipe whose
`level` could fall outside 1 to 30 (a number, or a setting's `min`/`max`) is refused at parse. The block needs no
`shared.register_on`. The report line is
`stage_levels: entry 6 stage level 20 (row 19): 160 missions, 46 pages, 4 difficulties` (`difficulties [1, 3]`
when the block lists some). Two recipes writing one
row with different levels conflict on the bytes at build; at load the later mod wins and the log says so.

### Stage scripts: `[[shared.script_block]]` and `[[shared.script_set]]`

Entries 2426 to 2625 hold the stage scripts, each a six-section container: `u32 section_count` (6), then six
`(u32 offset, u32 size)` pairs, the sections in order, with section 5 ending at the entry's end. Section 5 starts
with `u32 block_count`, then one `u32` offset per block (from the start of section 5), then the blocks. A block is
`u32 parent`, `u32 key`, two flag bytes, a `u8` condition count, a `u8` effect count, then its conditions and then
its effects, 32 bytes each. The modkit writes sections 0 to 4 back as read and rebuilds section 5 and the section
table. All 200 vanilla entries decode and re-encode byte for byte (`tests/stage_script.rs`).

Both kinds read at load, so they build with `--patch` only, like `[[shared.stage_level]]`. They need no
`shared.register_on`.

- `[[shared.script_set]]` applies to the vanilla blocks. Its `from` is the vanilla value of that field; when the
  vanilla field differs, the recipe is refused.
- `[[shared.script_block]]` blocks go after the vanilla blocks, in mod id order and then in the order the recipe
  lists them. The entry is written once with all of them.
- Two recipes that set one byte to different values conflict at build. The error names both recipes, the entry,
  block, record, index and offset. Equal values merge. At load the later mod wins, and the log says so, as with the
  other shared blocks.
- Refused, with a message that names the block: an entry outside 2426 to 2625; an entry that does not decode; a
  `block` or `index` out of range; a record that is not 64 hex digits; more than 255 records of one kind; a `set`
  whose `offset` and `width` run past the 32-byte record; a `from` that differs from the vanilla field.

`tests/fixtures/stage_script/hyper_l5.toml` is the level 5 recipe for the Hyper script: it appends the start block
of entries 2507 and 2547 and sets the raised and zeroed effects of both. Built with `--patch` and applied, it writes
entries 2507 and 2547 whose length and CRC-32 match the reference build pinned in `tests/stage_script.rs`.

### Example: O. Luffy with Gear 4

`tests/fixtures/luffy_oni_gear4.toml`:

```toml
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

An `edits.toml` may carry row patches on the shared tables, which `moveset_patcher` checks against the player's
archive and merges with other mods' rows at load (`src/rows.rs`). Tables: 59, 63, 64 (key `{ w0 }`), 60, 61, 62
(key `{ w0, w1, n }`, `n` the place among the group's rows with that `w1`, default 0; an add names `{ w0, w1 }`),
67 (key `{ w0, w1 }`), 3360 and 268-640 (key `{ row }`, replace, or append at `row = count`, `count + 1`, ... in
order with no gap), 56 (status definitions, key `{ w0 }` = the status slot, replace, or add at `w0 = count` with
the whole `row` or `copy_of`; the game's per-frame status keeper loops a fixed 24 slots, so a row 24 or later may be
ignored), 0 and 17 (key `{ w0 }`, replace only), 19 and 50 (key `{ row }`, replace only; their rows have a
fixed count, so the key is the row number and not a word), 40 (key `{ row }`, replace only, the fixed-row table
`cell_set` writes), and 20 (mission rewards, replace only, key `{ part, row }`: part `missions` is 250 0x30-byte
records from `+0x0`, one per mission, `u32` reward base in `w0`; part `keyed` is 10 0x30-byte records from `0x36fc`,
`u32` base in `w0` and `u16` mission key in the low half of `w1`, read only by the mode-5 reward branch, which takes
the first record whose key is the mission, else record 9). Entries 268-640 are the per-actor state effect rows, entry = 268 + actor type, 96-byte rows. The
full list is `oppw4-modkit/crates/oppw4-modkit/src/gamedata/tables.toml`. Entry 32 is not supported.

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

An add carries the whole `row`, or `copy_of = { table = N, key = { ... } }` to copy a base row of any rows table
(keyed the way that table is) with `set` applied to the copy; a `--patch` build pins the source table's CRC too.
Example, Roger's entry 569 row 11 appended to Hancock's entry 278 (26 rows):

```toml
[[row]]
table = 278
op = "add"
key = { row = 26 }
copy_of = { table = 569, key = { row = 11 } }
```

A delete carries the base `row`; a group replace may carry `was_row`. A row that does
not match the base refuses the whole mod. Two mods setting one word to different values, adding one key with
different rows, or replacing and deleting one row: the first mod by id applies and the other is refused. `seen_in`,
`also_used_by` and `reason` (from `tools/split_tables.py`) are accepted and not read.

**Split on write (`for`).** A replace with `for = [entries]` (one character's moveset entries) is not written to
the vanilla row. The patcher copies every attack those entries fire (section 2 or 3 word 2) whose chain reaches the
row: the entry 59 row, its 60/61/62 rows, its 63 row (word 9) and 64 row (word 8), or the 63/64 row keyed like the attack when that word is
`0xffffffff` (copied under the attack's copy key), and every entry 60 word 3 child
the same way. Copies get keys from `0x01000000 + ((fnv1a(mod id) mod 0x10000) << 8)` upward, skipping any value used
in entries 59-64 or a moveset entry (the `ids` rule), so a rebuild is identical. Inside the copies 59 word 8/9 and 60
word 3 point at the copies; 61 and 62 rows are copied as they are. The change lands on the copy, and section 2 and 3
word 2 of the listed entries are repointed to the copied keys. Section 1 (move ids) is not touched. Two mods copying
one row for different characters both apply; two mods copying one attack for the same entry conflict.

## Tests

The library (`oppw4_modkit`) lives in `oppw4-modkit/crates/oppw4-modkit`; this package
(`oppw4-modkit-cli`) holds the `oppw4-modkit` binary (also built as `moveset-tool`), the `moveset-dump` binary and `convert`, `dump` and `view`.
The library tests described below (`build`, `golden`, `patch`, `skills`, `cell_set`, ...) run in the patcher repo
with `cargo test -p oppw4-modkit`. Here only `tests/convert.rs` runs:

```
OPPW4_LINKDATA_A=/path/to/vanilla/LINKDATA_A.BIN cargo test -p oppw4-modkit-cli
```

`tests/build.rs` runs against a small made-up archive: conflicts are refused, agreeing edits merge, records are
copied in key order. `tests/golden.rs` builds each fixture with `--single` and compares every file byte for byte
with the mods made by the older Python builders. It needs two paths outside this repository and is skipped
without them:

```
OPPW4_LINKDATA_A=/path/to/vanilla/LINKDATA_A.BIN OPPW4_GOLDEN_DIR=/path/to/golden cargo test -p oppw4-modkit
```

`tests/patch.rs` builds each fixture with `--patch`, runs `apply` on the shipped `edits.toml` and compares every
entry it produces with the payloads the full-copy mod ships (`<id>.bin`, `entryN.lua`). It also checks the
installed set merged together, and the refusals: a wrong CRC, no `[vanilla]`, and two mods replacing one moveset.

`tests/skills.rs` builds `tests/fixtures/skill41_captains_wisdom.toml` (one `effect_set` cell) and a one-cell
`skill_row_set` recipe against the vanilla archive, then checks byte for byte that the rebuilt entry changes only
that cell and nothing else in entries 19 and 50. It needs the vanilla archive and is skipped without it:

```
OPPW4_LINKDATA_A=/path/to/vanilla/LINKDATA_A.BIN cargo test -p oppw4-modkit
```

`tests/cell_set.rs` does the same for a one-cell `cell_set` recipe (entry 40 row 10 type, in `--single`,
`--patch` and the default layout), compares the built entry 40 payload byte for byte with the hand-built Hancock
report, and covers the out-of-range cells and the conflicting and agreeing claims. The archive tests are skipped
without it, and so is the report comparison when the report is not there. The parse-only refusals always run.

`tests/stage_level.rs` covers `[[setting]]` and `[[shared.stage_level]]`: defaults and the settings file text,
values 1, 20 and 30 taken, 0, 31, text, a fraction and an unparsable file skipping the edit, the parse refusals,
the non-patch layouts refusing the recipe, and (with the archive) levels 1, 20 and 30 written as rows 0, 19 and 29
on all four difficulties of the selected missions and every used page, skipped missions and unused pages unchanged;
`difficulties` writing only its columns on missions and pages and its refusals; and a raising block and an
`is = false` lowering block on one mission tested on both sides of the boundary.

`OPPW4_GOLDEN_DIR` holds one folder per mod id (`luffy_oni_gear4/` for the Luffy mod with the growth-node
coin edits, built from `luffy_oni_gear4_coins.toml`, and `mihawk_level2/`).

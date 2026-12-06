# Recipe format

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

- `direct` (the default) calls `character.find(name):replace_movesets(oppw4_modkit.moveset_file(...))` on
  one character, so the recipe must name exactly one `register_on` character. In a `--single` mod that also edits
  shared tables, `direct` registers them with `oppw4_modkit.moveset({ payload_hex = ..., target_entry = N })` on
  `shared.register_on[0]`.
- `probe` writes a `register` helper that tries each known `oppw4_modkit` call form on each character in turn.
  The O. Luffy mod uses this form and loads: the plugin log shows entries 0, 17, 67 and 234 registered. The shared
  mod always uses it.

`[vanilla]` maps entry numbers to the CRC32 of the vanilla entry, for example `82 = 0x1234abcd`. `--patch` writes
it into the shipped `edits.toml`. A recipe that already has a `[vanilla]` table must match the archive.

## Movesets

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
`oppw4_modkit.moveset({ payload_hex = ..., target_entry = N })`. The plugin takes `target_entry` before the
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

## Shared tables

`shared.register_on` names the characters whose Lua registration carries the `[shared]` edits. Every shared edit
needs it except `stage_level`, `script_block` and `script_set`. `form_group` adds its row after the last row of
its group, in mod id order, and skips a row that is already there.

### Attacks and hits: entries 59 to 64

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

### Skills: entries 19 and 50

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

### Fixed-row tables: entry 40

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

### Costumes: entry 3

Entry 3 holds the actors' costume lists and the 704 costume (variant) records. Row offsets here are positions in
the entry. The game's copy of an actor row starts 0x10 bytes earlier, so the game's `+0x4c` is `+0x3c` here. A `[[shared.costume_add]]` block writes these bytes and no others (payload offsets):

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
| the default layout | `is not built as [[row]] patches; build it with --patch` |

An actor whose row `+0x3c` is not zero, or whose category flags lack bit 0, gets a `warning:` line and no refusal.
The costume prompt skips such rows. Actor 8, Brook, is one.

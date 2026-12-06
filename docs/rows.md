# Row patches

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

## Split on write (`for`)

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

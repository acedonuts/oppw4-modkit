# Adding a table

How to let `[[row]]` patches edit one more LINKDATA_A entry. You write data only: one `[[table]]` block and one
test fixture. You do not write Rust.

A mod that ships `[[row]]` patches names only `oppw4_modkit` in its `mod.toml` (`plugins = ["oppw4_modkit"]`);
`moveset_patcher` and `skin_patcher` stay as aliases for old mods.

Set these first, in the same shell (N is the entry you are adding):

```sh
PATCHER=/path/to/oppw4-modkit
OPPW4=/path/to/oppw4
LINKDATA_A=/path/to/vanilla/LINKDATA/CMN/LINKDATA_A.BIN
N=57
```

## 1. Measure

Run from `$OPPW4`:

```sh
python3 -I tools/table_layout.py entry $N
```

It must end with `PASS`. If it says `no spec for entry N`, the entry is not in
the layout table yet: add its spec to `SPECS` in `tools/table_layout.py`, run
`python3 -I tools/table_layout.py check`, and come back.

Copy these lines of the output into step 2:

| Output line | Field in `tables.toml` |
|---|---|
| `header_bytes 16` | `header = 16` |
| `count_word +0x00 u32 = 4 (row count)` | `count = "word0"` |
| `count_word` says no count word, rows fill the payload | `count = "to_end"` |
| a fixed number of rows that word 0 does not hold | `count = { fixed = N }` |
| `row_size 16` | `row_size = 16` |
| `key_words w0 ...`, `key_unique yes` | `key = ["w0"]` |
| `key_words` names w0 and w1 together, `key_unique yes` | `key = ["w0", "w1"]` |
| `key_unique no` (the row is addressed by its index) | `key = ["row"]` |
| `key_words` says w0 equals the row position | also `w0_is_row = true` |
| `key_words` says only part of w0 (for example its low u16) equals the row position | do not set `w0_is_row`: it compares the whole word; use the key the rest of the line gives |
| `tail_bytes` not 0 | nothing: bytes after the last row are kept as they are |

Example, entry 57: `header_bytes 16`, `count_word +0x00 u32 = 4 (row count)`, `row_size 16`, `key_words w0`,
`key_unique yes`, `tail_bytes 0`.

## 2. Describe

Add one block at the end of `$PATCHER/crates/oppw4-modkit/src/gamedata/tables.toml`. The comment at the top of
that file explains every field. For entry 57:

```toml
[[table]]
entry = 57
name = "multipliers"
header = 16
count = "word0"
row_size = 16
key = ["w0"]
ops = ["replace"]
```

- `name`: what the game data is, lower_snake_case. `shape` often says only "flat row array"; then take it from `how_rows_found` (what the rows name or hold). It is a label only: a reasonable guess is fine, nothing reads it.
- `ops`: `["replace"]` unless the work order says the game reads added or removed rows. Add `"add"` (and
  `add_at`) or `"delete"` only when it does.
- `kind` is `"rows"` (the default) for one flat array of rows. Two other kinds cover the rest, still with no Rust:

  - An offset table (`shape` says offset table or chunk bundle; `table_layout.py entry` checks its count word,
    offsets and first block): `kind = "blocks"`, `first_block` = the offset of block 0, and `block = "raw"` with
    `ops = ["replace"]` (a patch replaces one whole block), or `block = "names"` with `ops = ["name_set"]` when every
    block is `{u32 n, n x {u32 offset from the block start, u32 length incl. NUL}, names, zero padding to 16}` (entry
    33). Leave out `header`, `count`, `row_size` and `key`. A names table can also take `"name_add"` (alone or with
    `"name_set"`): it appends one name to a block; see "Appending a name" below.

    ```toml
    [[table]]
    entry = 54
    name = "actor_blocks"
    kind = "blocks"
    first_block = 0xd50
    block = "raw"
    ops = ["replace"]
    ```

  - Several fixed tables in one payload (`shape` says multi-table entry): `kind = "parts"`, `ops = ["replace"]`, and
    one `[[table.part]]` per table with `name`, `start`, `count = { fixed = N }` and `row_size`, in payload order and
    not overlapping. Bytes no part names are kept. Each part's start and count must be measured so that the parts
    fit whole (entry 3's categories: 104 records of 0x34 from `0xc654`). Leave out `header`, `count`, `row_size` and
    `key` at the table level.

  If the entry fits none of the three, stop and report: it needs a new kind, which is Rust work.

## 3. Test

```sh
cp $PATCHER/crates/oppw4-modkit/tests/tables/TEMPLATE.toml $PATCHER/crates/oppw4-modkit/tests/tables/$N.toml
```

Fill every `<...>` in `N.toml`. The comment at the top of the template says where each value comes from: one
`replace` of one word that is not part of the key, its vanilla value in `was`, the new value in `set`, and the
entry's CRC32 in `[vanilla]`. For a `blocks` or `parts` table the template's comment gives the `[[row]]` to use instead: a
raw block's new bytes as hex (make it a different length from the vanilla block, so the later offsets move), a
`name_set` to a longer name, or one word of one part's row. Delete the template's comment lines. Then, from `$OPPW4`:

```sh
python3 -I tools/table_layout.py expect $PATCHER/crates/oppw4-modkit/tests/tables/$N.toml
```

Paste the printed sha256 into `expect_sha256`. If `expect` stops with an error (a `was` value that is not the
vanilla value, a wrong CRC), fix the fixture and run it again.

## 4. Check

From `$PATCHER`:

```sh
OPPW4_LINKDATA_A=$LINKDATA_A cargo test -p oppw4-modkit
```

Every `test result` line must say `0 failed`. Adding a table needs no change to any `.rs` file; if a Rust test fails because of the new table, stop and report it, it is a bug in the tool. To see that your fixture ran, add `--test tables -- --nocapture`
to the same command: it prints `tables: <count> fixtures checked`, one more than before. Then from `$OPPW4`, after building the SDK CLI
(`cargo build -p oppw4-modkit-cli` in `$PATCHER`; `tools/patchcheck.py` runs `$PATCHER/target/debug/oppw4-modkit`):

```sh
python3 -I tools/patchcheck.py
```

Every recipe that passed before your change must still pass (run it once before adding the table to get that list); a table change adds no failures.

If a check fails and the fix would need a change outside `tables.toml` and `tests/tables/$N.toml`, stop and report
the failing line instead.

## Appending a name (`name_add`)

A `blocks` table with `block = "names"` and `"name_add"` in `ops` takes one new name per `[[row]]`. The name gets
the number `index`, which must be the block's next free number (its name count before the add). The write adds
one `{offset, length}` pair, moves every existing name offset of that block by 8, appends the name and its NUL,
pads the block to 16 again, and moves every later block's offset in the table header by the block's growth. Every
other byte stays as it was. Two adds in one mod on one block take the next numbers in order, with no gap.

Entry 32 (`resource_names`, 15 name blocks from `0x40`) takes `name_add` only. Block 2 holds the effect resource
names (`CE1Effect［...］`) that entry 3359 row `+0` numbers. A new effect resource is three rows: the name, an
entry 3359 row pointing at its number, and an entry 3360 row whose `+0` u16 is the new 3359 row:

```toml
[[row]]
table = 32
op = "name_add"
key = { block = 2 }
index = 0x91e          # vanilla block 2 holds 0x91e names
name = "CE1Effect［0110_HNC_H1_ARROW］"

[[row]]
table = 3359
op = "add"
key = { row = 0x91e }  # vanilla 3359 has 0x91e rows
row = [0x91e, 0x97485e9b, 0x18c041, 0x0]   # +0 name number, +4 the constant every row holds, +8 flags

[[row]]
table = 3360
op = "add"
key = { row = 0x5f22 } # vanilla 3360 has 0x5f22 rows; this is the new effect id
row = [0xffff091e, 0x0, 0x3f800000, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x3f800000, 0x3f800000, 0x3f800000, 0xbf800000, 0xbf800000, 0xbf800000, 0x0]
```

Entry 3359 `+4` is `0x97485e9b` in all 2334 vanilla rows; no reader of 3359 reads it (the oppw4 repo's
`wiki/ledgers/fields.tsv`, row `e3359 w1`). Copy it unchanged.

If two mods both add a name at the same number, the build refuses the later one (or, with later-wins merging,
the later name replaces the earlier one).


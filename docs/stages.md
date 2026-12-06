# Stages

## Stage levels: `[[shared.stage_level]]`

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

## Stage scripts: `[[shared.script_block]]` and `[[shared.script_set]]`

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

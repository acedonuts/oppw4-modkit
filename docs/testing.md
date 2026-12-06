# Tests

The library (`oppw4_modkit`) is in `crates/oppw4-modkit`. The CLI package (`oppw4-modkit-cli`, in `crates/oppw4-modkit-cli`) holds the binaries and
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

Plugin tests, in `plugins/oppw4_modkit/src/`, build only for Windows, because the loader's `plugin-sdk` needs `toml`
on Windows only. Run them on the Windows target, with Wine as the test runner:

```
cargo test --target x86_64-pc-windows-gnu -p oppw4-modkit-plugin
```

A plain `cargo test` in this workspace runs the library and CLI tests and skips the plugin.

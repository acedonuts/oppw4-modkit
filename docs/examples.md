# Examples

## Example: O. Luffy with Gear 4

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

## Example: Mihawk, level 2 charge always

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

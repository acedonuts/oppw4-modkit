local oppw4_modkit = require("oppw4_modkit")

local my_movesets = oppw4_modkit.moveset({
  payload_file = "garp_moveset_readable.json",
})

character.find("garp"):replace_movesets(my_movesets)

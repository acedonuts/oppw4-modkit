pub(crate) const PLUGIN_ID: &str = "oppw4_modkit";
pub(crate) static MODULE_IDS: [&str; 2] = [PLUGIN_ID, "moveset_patcher"];
pub(crate) const LINKDATA_A_NAME: &str = "LINKDATA_A.BIN";
pub(crate) const LINKDATA_MAGIC: u32 = 0x0007_7df9;
pub(crate) const TABLE_OFFSET: usize = 0x10;
pub(crate) const RECORD_SIZE: usize = 0x10;
pub(crate) const OFFSET_GRANULARITY: usize = 0x100;
/// In the costume unlock check: the slot byte read.
pub(crate) const GRANT_SITE_RVA: usize = 0x12f541e;
pub(crate) const GRANT_SITE_BYTES: [u8; 8] = [0x0f, 0xb6, 0x94, 0x08, 0x60, 0x01, 0x00, 0x00];

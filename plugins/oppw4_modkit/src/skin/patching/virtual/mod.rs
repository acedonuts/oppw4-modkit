mod added;
mod file;
mod handles;
mod manager;
mod table;

pub use file::{open_virtual_replacement, VirtualFile};
pub use handles::{VirtualHandle, VirtualHandleTable};
pub use added::{added_index_block, build_added_file_table, build_served_index};
pub use manager::{ServedIndex, VirtualManager};
pub use table::{
    assign_virtual_bin_offsets, attach_mod_file_sizes, build_virtualization_table,
    build_virtualization_table_from_assets,
};
pub use table::{ReplacementMode, VirtualReplacement, VirtualReplacementFile};

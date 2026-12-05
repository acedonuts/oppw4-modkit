use std::collections::HashMap;

use super::manager::EXTERNAL_FLAGS;
use crate::skin::log;
use crate::skin::patching::{ModAsset, ReplacementMode, VirtualReplacement};
use rdb::{ArchiveScan, NameHashEntry, RdbBlock, RdbIndex};

const G1T_TYPE: u32 = 0xafbe_c60c;
const ZERO_FIELDS: [usize; 3] = [0x0c, 0x14, 0x30];

pub fn build_added_file_table(
    scan: &ArchiveScan<'_>,
    index: &RdbIndex,
    assets: &[ModAsset],
    catalog: &[NameHashEntry],
) -> Vec<VirtualReplacement> {
    let blocks: HashMap<u32, &RdbBlock> = index
        .blocks
        .iter()
        .map(|block| (block.primary_hash, block))
        .collect();
    scan.files
        .iter()
        .filter(|file| file.block.is_none())
        .filter_map(|file| {
            let hash = rdb::parse_prefixed_hex_hash(&file.file_name)?;
            let asset = assets
                .iter()
                .find(|asset| asset.file_name.eq_ignore_ascii_case(&file.file_name))?;
            let template = find_template(&file.file_name, &blocks, catalog)?;
            if let Some(field) = nonzero_reserved_field(template) {
                log::write_line(format!(
                    "ADD FILE {}: id=0x{hash:08x} refused, template 0x{:08x} has nonzero +0x{field:02x}",
                    scan.archive_name, template.primary_hash
                ));
                return None;
            }
            Some(added_replacement(scan, hash, asset, template))
        })
        .collect()
}

fn find_template<'a>(
    file_name: &str,
    blocks: &HashMap<u32, &'a RdbBlock>,
    catalog: &[NameHashEntry],
) -> Option<&'a RdbBlock> {
    let wanted = extension(file_name)?;
    let same_extension: Vec<&RdbBlock> = catalog
        .iter()
        .filter(|entry| {
            extension(&entry.name).is_some_and(|other| other.eq_ignore_ascii_case(wanted))
        })
        .filter_map(|entry| blocks.get(&entry.hash).copied())
        .collect();
    let kind = if wanted.eq_ignore_ascii_case("g1t") {
        G1T_TYPE
    } else {
        retail_type(&same_extension)?
    };
    same_extension.into_iter().find(|block| {
        block.field_28 == kind
            && block.raw.len() >= 0x38
            && block.field_10 != 0
            && (block.field_10 as usize) < block.raw.len()
    })
}

fn retail_type(blocks: &[&RdbBlock]) -> Option<u32> {
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for block in blocks {
        *counts.entry(block.field_28).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(kind, count)| (*count, *kind))
        .map(|(kind, _)| kind)
}

fn nonzero_reserved_field(block: &RdbBlock) -> Option<usize> {
    ZERO_FIELDS
        .into_iter()
        .find(|&field| block.raw[field..field + 4] != [0, 0, 0, 0])
}

fn extension(file_name: &str) -> Option<&str> {
    file_name.rsplit_once('.').map(|(_, extension)| extension)
}

fn added_replacement(
    scan: &ArchiveScan<'_>,
    hash: u32,
    asset: &ModAsset,
    template: &RdbBlock,
) -> VirtualReplacement {
    let prefix_len = template.raw.len() - template.field_10 as usize;
    let mut prefix = template.raw[..prefix_len].to_vec();
    prefix[0x24..0x28].copy_from_slice(&hash.to_le_bytes());
    VirtualReplacement {
        archive_name: scan.archive_name.clone(),
        file_name: asset.file_name.clone(),
        source: asset.source.clone(),
        mode: ReplacementMode::Virtual,
        mod_size: None,
        hash,
        rdb_block_offset: 0,
        original_data_offset: 0,
        original_bin_offset: None,
        original_bin_size: None,
        virtual_bin_offset: None,
        rdb_tail_offset: None,
        original_tail: None,
        virtual_prefix: Some(prefix),
        template_block: Some(template.raw.clone()),
    }
}

pub fn added_index_block(replacement: &VirtualReplacement) -> Option<Vec<u8>> {
    let template = replacement.template_block.as_ref()?;
    let size = replacement.mod_size?;
    if template.len() < 0x38 {
        return None;
    }
    let mut block = template.clone();
    block[0x18..0x20].copy_from_slice(&size.to_le_bytes());
    block[0x24..0x28].copy_from_slice(&replacement.hash.to_le_bytes());
    block[0x2c..0x30].copy_from_slice(&EXTERNAL_FLAGS.to_le_bytes());
    Some(block)
}

pub fn build_served_index(
    original: &[u8],
    archive_name: &str,
    replacements: &[VirtualReplacement],
    patch_existing: impl FnOnce(&mut [u8]),
) -> Option<Vec<u8>> {
    let mut added: Vec<(u32, Vec<u8>)> = replacements
        .iter()
        .filter(|replacement| replacement.archive_name.eq_ignore_ascii_case(archive_name))
        .filter_map(|replacement| Some((replacement.hash, added_index_block(replacement)?)))
        .collect();
    if added.is_empty() {
        return None;
    }
    added.sort_by_key(|(hash, _)| *hash);

    let mut patched = original.to_vec();
    patch_existing(&mut patched);
    let index = rdb::parse_rdb(&patched).ok()?;
    let (terminator, sorted) = index.blocks.split_last()?;

    let mut served = patched[..index.header.first_block_offset as usize].to_vec();
    let mut pending = added.iter().peekable();
    for block in sorted.iter() {
        while let Some((_, bytes)) = pending.next_if(|(hash, _)| *hash < block.primary_hash) {
            push_block(&mut served, bytes);
        }
        push_block(&mut served, &block.raw);
    }
    for (_, bytes) in pending {
        push_block(&mut served, bytes);
    }
    push_block(&mut served, &terminator.raw);

    let count = index.header.declared_count + added.len() as u32;
    served[0x10..0x14].copy_from_slice(&count.to_le_bytes());
    let terminator_id = u32::from_le_bytes(served[0x14..0x18].try_into().ok()?);
    let last_id = rdb::parse_rdb(&served).ok()?.blocks.last()?.primary_hash;
    if terminator_id != last_id {
        log::write_line(format!(
            "{archive_name}: served index refused, header +0x14 0x{terminator_id:08x} != last block 0x{last_id:08x}"
        ));
        return None;
    }
    Some(served)
}

fn push_block(target: &mut Vec<u8>, block: &[u8]) {
    target.extend_from_slice(block);
    while target.len() % 4 != 0 {
        target.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::patching::{
        assign_virtual_bin_offsets, attach_mod_file_sizes, build_virtualization_table_from_assets,
        ReplacementSource, VirtualManager,
    };

    fn block(id: u32, kind: u32, flags: u32, tail: &str) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x38];
        bytes[0..8].copy_from_slice(b"IDRK0000");
        bytes[0x18..0x20].copy_from_slice(&0x40u64.to_le_bytes());
        bytes[0x24..0x28].copy_from_slice(&id.to_le_bytes());
        bytes[0x28..0x2c].copy_from_slice(&kind.to_le_bytes());
        bytes[0x2c..0x30].copy_from_slice(&flags.to_le_bytes());
        bytes[0x20..0x24].copy_from_slice(&0x77u32.to_le_bytes());
        bytes[0x34..0x38].copy_from_slice(&[5, 6, 7, 8]);
        let tail_len = if tail.is_empty() { 0 } else { tail.len() + 1 };
        bytes.extend_from_slice(tail.as_bytes());
        if tail_len != 0 {
            bytes.push(0);
        }
        let length = bytes.len() as u32;
        bytes[0x08..0x0c].copy_from_slice(&length.to_le_bytes());
        bytes[0x10..0x14].copy_from_slice(&(tail_len as u32).to_le_bytes());
        bytes
    }

    fn fixture_index(blocks: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x20];
        bytes[0..8].copy_from_slice(b"_DRK0000");
        bytes[0x08..0x0c].copy_from_slice(&0x20u32.to_le_bytes());
        bytes[0x0c..0x10].copy_from_slice(&0x0au32.to_le_bytes());
        bytes[0x10..0x14].copy_from_slice(&(blocks.len() as u32).to_le_bytes());
        bytes[0x14..0x18].copy_from_slice(&0x50u32.to_le_bytes());
        bytes[0x18..0x1d].copy_from_slice(b"data/");
        for block in blocks {
            push_block(&mut bytes, block);
        }
        bytes
    }

    #[test]
    fn new_g1t_id_gets_a_sorted_index_block_and_a_served_payload() {
        let root = std::env::temp_dir().join(format!("oppw4-added-file-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let payload: Vec<u8> = (0..0x1234u32).map(|value| value as u8 ^ 0x5a).collect();
        let asset_path = root.join("0x00000200.g1t");
        std::fs::write(&asset_path, &payload).unwrap();

        let original = fixture_index(&[
            block(0x100, G1T_TYPE, 0x0012_0000, "d4d68b6@146c4"),
            block(0x300, 0x1111_1111, 0x0002_0000, "10@20"),
            block(0x50, 0xbf6b_52c7, 0x0001_0000, ""),
        ]);
        let index = rdb::parse_rdb(&original).unwrap();
        let catalog = vec![NameHashEntry {
            name: "tex.g1t".to_string(),
            hash: 0x100,
        }];
        let assets = vec![ModAsset {
            file_name: "0x00000200.g1t".to_string(),
            source: ReplacementSource::File(asset_path.clone()),
        }];
        let names = ["0x00000200.g1t"];
        let scan = rdb::scan_archive_names_with_catalog("MaterialEditor", &index, names, &catalog);

        let mut replacements = build_virtualization_table_from_assets(&scan, &assets);
        assert!(replacements.is_empty());
        replacements.extend(build_added_file_table(&scan, &index, &assets, &catalog));
        assert_eq!(replacements.len(), 1);
        let replacements = attach_mod_file_sizes(replacements).unwrap();
        let replacements = assign_virtual_bin_offsets(replacements, "MaterialEditor", 0x2_9876);
        assert_eq!(replacements[0].virtual_bin_offset, None);

        let manager = VirtualManager::new(replacements.clone());
        let served = build_served_index(&original, "MaterialEditor", &replacements, |buffer| {
            manager.patch_archive_index_external_flags("MaterialEditor", 0, buffer);
        })
        .unwrap();

        assert_eq!(&served[..0x10], &original[..0x10]);
        assert_eq!(u32::from_le_bytes(served[0x10..0x14].try_into().unwrap()), 4);
        assert_eq!(&served[0x14..0x20], &original[0x14..0x20]);
        let parsed = rdb::parse_rdb(&served).unwrap();
        let ids: Vec<_> = parsed.blocks.iter().map(|block| block.primary_hash).collect();
        assert_eq!(ids, vec![0x100, 0x200, 0x300, 0x50]);
        assert_eq!(
            u32::from_le_bytes(served[0x14..0x18].try_into().unwrap()),
            parsed.blocks.last().unwrap().primary_hash
        );
        assert_eq!(parsed.blocks[0].raw, index.blocks[0].raw);
        assert_eq!(parsed.blocks[2].raw, index.blocks[1].raw);
        assert_eq!(parsed.blocks[3].raw, index.blocks[2].raw);

        let template = &index.blocks[0];
        let added = &parsed.blocks[1];
        assert_eq!(added.raw.len(), template.raw.len());
        assert_eq!(&added.raw[0x00..0x18], &template.raw[0x00..0x18]);
        assert_eq!(&added.raw[0x18..0x20], &0x1234u64.to_le_bytes());
        assert_eq!(&added.raw[0x20..0x24], &template.raw[0x20..0x24]);
        assert_eq!(added.primary_hash, 0x200);
        assert_eq!(added.field_28, G1T_TYPE);
        assert_eq!(added.field_2c, EXTERNAL_FLAGS);
        assert_eq!(&added.raw[0x30..], &template.raw[0x30..]);
        assert_eq!(
            rdb::parse_block_tail(added).unwrap().raw,
            "d4d68b6@146c4".to_string()
        );

        let mut replaced = replacements[0].clone();
        replaced.template_block = None;
        replaced.virtual_prefix = None;
        replaced.hash = 0x100;
        replaced.rdb_block_offset = template.offset;
        let mut replaced_index = original.clone();
        VirtualManager::new(vec![replaced]).patch_archive_index_external_flags(
            "MaterialEditor",
            0,
            &mut replaced_index,
        );
        let replaced_block = &rdb::parse_rdb(&replaced_index).unwrap().blocks[0];
        let mut expected = replaced_block.raw.clone();
        expected[0x24..0x28].copy_from_slice(&0x200u32.to_le_bytes());
        assert_eq!(added.raw, expected);

        let mut manager = manager;
        let handle = manager
            .open_by_path_fragment("data/0x00000200.g1t")
            .unwrap()
            .unwrap();
        let prefix_len = added.raw.len() - added.field_10 as usize;
        let mut served_file = vec![0u8; manager.size(handle).unwrap() as usize];
        let mut filled = 0;
        while filled < served_file.len() {
            filled += manager.read(handle, &mut served_file[filled..]).unwrap();
        }
        assert_eq!(served_file.len(), prefix_len + payload.len());
        assert_eq!(&served_file[0x24..0x28], &0x200u32.to_le_bytes());
        assert_eq!(&served_file[prefix_len..], &payload[..]);

        manager.set_served_indexes(vec![crate::skin::patching::ServedIndex {
            archive_name: "MaterialEditor".to_string(),
            bytes: served.clone(),
        }]);
        assert!(manager
            .open_served_index(r"S:\game\MaterialEditor.rdb.bin")
            .is_none());
        let (index_handle, _) = manager
            .open_served_index(r"S:\game\File\CMN\AssetRelease\Retail\MaterialEditor.rdb")
            .unwrap();
        assert_eq!(manager.size(index_handle).unwrap(), served.len() as u64);

        let _ = std::fs::remove_dir_all(root);
    }
}

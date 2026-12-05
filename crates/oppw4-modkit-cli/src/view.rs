use oppw4_modkit::{
    container::LinkData,
    tables::{
        self, growth_node_offsets, read_field, slot_for_index, CostumeRow, Field, FormGroups,
        COSTUMES_ENTRY, MAX_ACTOR, EFFECT_ENTRY,
        EFFECT_FIELDS, EFFECT_ROW_SIZE, EFFECT_ROWS, EFFECT_START, FORM_GROUPS_ENTRY, GROWTH_ENTRY,
        GROWTH_FIELDS, SKILL19_ENTRY, SKILL19_FIELDS, SKILL19_ROWS, SKILL19_ROW_SIZE, SKILLS_ENTRY,
        SKILL_FIELDS, SKILL_ROW_SIZE,
    },
};

const HEX_FIELDS: &[&str] = &["owner", "owner2", "form", "actor", "n30", "links"];

pub struct ViewArgs {
    pub entry: usize,
    pub filters: Vec<(String, u32)>,
    pub json: bool,
}

type Row = Vec<(String, u32)>;

pub fn view(linkdata: &LinkData, args: &ViewArgs) -> Result<String, String> {
    let bytes = linkdata.entry(args.entry)?;
    let (label, rows) = match args.entry {
        SKILLS_ENTRY => ("row", skill_rows(&bytes)?),
        COSTUMES_ENTRY => ("actor", costume_rows(&bytes)?),
        GROWTH_ENTRY => {
            tables::check_growth(&bytes)?;
            ("node", growth_rows(&bytes)?)
        }
        SKILL19_ENTRY => {
            tables::check_skill19(&bytes)?;
            ("row", skill19_rows(&bytes)?)
        }
        EFFECT_ENTRY => {
            tables::check_effect(&bytes)?;
            ("row", effect_rows(&bytes)?)
        }
        FORM_GROUPS_ENTRY => ("row", group_rows(&bytes)?),
        other => {
            return Err(format!(
                "view knows entries 0 (skills), 3 (costume lists), 17 (growth maps), 19 (the skill table), 50 (skill effect values) and 67 (form groups), not {other}; use dump"
            ))
        }
    };
    if let Some(first) = rows.first() {
        for (name, _) in &args.filters {
            if !first.iter().any(|(field, _)| field == name) {
                let names = first
                    .iter()
                    .map(|(field, _)| field.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!(
                    "entry {} has no field {name:?} (fields: {names})",
                    args.entry
                ));
            }
        }
    }
    let mut out = String::new();
    for row in rows.iter().filter(|row| {
        args.filters.iter().all(|(name, value)| {
            row.iter()
                .any(|(field, actual)| field == name && actual == value)
        })
    }) {
        if args.json {
            let body = row
                .iter()
                .map(|(name, value)| format!("\"{name}\":{value}"))
                .collect::<Vec<_>>()
                .join(",");
            out.push_str(&format!("{{{body}}}\n"));
        } else {
            let (first, rest) = row.split_first().unwrap();
            let body = rest
                .iter()
                .map(|(name, value)| format!("{name}={}", show(name, *value)))
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!("{label} {}: {body}\n", first.1));
        }
    }
    Ok(out)
}

fn show(name: &str, value: u32) -> String {
    if HEX_FIELDS.contains(&name) {
        format!("0x{value:x}")
    } else if value == 0xffff_ffff {
        "-1".to_string()
    } else {
        value.to_string()
    }
}

fn fields_of(bytes: &[u8], base: usize, fields: &[Field]) -> Result<Row, String> {
    fields
        .iter()
        .map(|field| Ok((field.name.to_string(), read_field(bytes, base, *field)?)))
        .collect()
}

fn skill_rows(bytes: &[u8]) -> Result<Vec<Row>, String> {
    (0..tables::skill_row_count(bytes))
        .map(|row| {
            let mut fields = vec![("row".to_string(), row as u32)];
            fields.extend(fields_of(bytes, row * SKILL_ROW_SIZE, SKILL_FIELDS)?);
            let slot_index = fields
                .iter()
                .find(|(name, _)| name == "slot_index")
                .unwrap()
                .1;
            let at = fields
                .iter()
                .position(|(name, _)| name == "slot_index")
                .unwrap()
                + 1;
            fields.insert(
                at,
                (
                    "slot".to_string(),
                    slot_for_index(slot_index).unwrap_or(u32::MAX),
                ),
            );
            Ok(fields)
        })
        .collect()
}

fn growth_rows(bytes: &[u8]) -> Result<Vec<Row>, String> {
    growth_node_offsets(bytes)
        .map(|offset| fields_of(bytes, offset, GROWTH_FIELDS))
        .collect()
}

fn skill19_rows(bytes: &[u8]) -> Result<Vec<Row>, String> {
    (0..SKILL19_ROWS)
        .map(|row| {
            let mut fields = vec![("row".to_string(), row as u32)];
            fields.extend(fields_of(
                bytes,
                row * SKILL19_ROW_SIZE,
                SKILL19_FIELDS,
            )?);
            Ok(fields)
        })
        .collect()
}

fn effect_rows(bytes: &[u8]) -> Result<Vec<Row>, String> {
    (0..EFFECT_ROWS)
        .map(|row| {
            let mut fields = vec![("row".to_string(), row as u32)];
            fields.extend(fields_of(
                bytes,
                EFFECT_START + row * EFFECT_ROW_SIZE,
                EFFECT_FIELDS,
            )?);
            Ok(fields)
        })
        .collect()
}

/// Entry 3 actor rows that list a costume or carry a count: category, count, row `+0x4c`
/// (`prompt_off`) and the 14 list positions `s0`..`s13` (65535 is empty).
fn costume_rows(bytes: &[u8]) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for actor in 0..=MAX_ACTOR {
        let row = CostumeRow::read(bytes, actor)?;
        if row.filled() == 0 && row.count == 0 {
            continue;
        }
        let mut fields = vec![
            ("actor".to_string(), actor),
            ("category".to_string(), u32::from(row.category)),
            ("count".to_string(), u32::from(row.count)),
            ("prompt_off".to_string(), u32::from(row.prompt_off)),
        ];
        fields.extend(
            row.list
                .iter()
                .enumerate()
                .map(|(slot, &value)| (format!("s{slot}"), u32::from(value))),
        );
        rows.push(fields);
    }
    Ok(rows)
}

fn group_rows(bytes: &[u8]) -> Result<Vec<Row>, String> {
    Ok(FormGroups::parse(bytes)?
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| {
            vec![
                ("row".to_string(), index as u32),
                ("group".to_string(), row.group),
                ("actor".to_string(), row.actor),
                ("w2".to_string(), row.w2),
                ("w3".to_string(), row.w3),
            ]
        })
        .collect())
}

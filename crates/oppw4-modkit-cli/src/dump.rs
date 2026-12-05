use std::{fs, path::PathBuf};

use oppw4_modkit::container::{read_u32, LinkData};

const MOVESET_RECORD_SIZES_18: [usize; 18] = oppw4_modkit::moveset::RECORD_SIZES;

#[derive(Clone, Debug)]
pub struct DumpArgs {
    pub linkdata_path: PathBuf,
    pub entry: usize,
    pub format: Format,
    pub out_path: Option<PathBuf>,
    pub typed_words: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bin,
    Hex,
    Json,
}

pub enum Output {
    Bytes(Vec<u8>),
    Text(String),
}

pub const DUMP_USAGE: &str =
    "<LINKDATA_A.BIN> <entry-id> [--format bin|hex|json] [--out file] [--typed-words]";

impl DumpArgs {
    pub fn parse(raw: Vec<String>, usage: &dyn Fn() -> String) -> Result<Self, String> {
        if raw.len() < 2 {
            return Err(usage());
        }
        let mut args = raw.into_iter();
        let linkdata_path = PathBuf::from(args.next().unwrap());
        let entry = args.next().unwrap().parse::<usize>().map_err(|_| usage())?;
        let mut format = Format::Json;
        let mut out_path = None;
        let mut typed_words = false;

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--format" | "-f" => {
                    let Some(value) = args.next() else {
                        return Err(usage());
                    };
                    format = parse_format(&value).ok_or_else(usage)?;
                }
                "--out" | "-o" => {
                    let Some(value) = args.next() else {
                        return Err(usage());
                    };
                    out_path = Some(PathBuf::from(value));
                }
                "--hex-words" => typed_words = false,
                "--typed-words" => typed_words = true,
                _ => return Err(usage()),
            }
        }

        Ok(Self {
            linkdata_path,
            entry,
            format,
            out_path,
            typed_words,
        })
    }
}

fn parse_format(raw: &str) -> Option<Format> {
    match raw.to_ascii_lowercase().as_str() {
        "bin" | "raw" => Some(Format::Bin),
        "hex" => Some(Format::Hex),
        "json" => Some(Format::Json),
        _ => None,
    }
}

pub fn run_dump(args: DumpArgs) -> Result<(), String> {
    let linkdata = LinkData::open(&args.linkdata_path)?;
    let payload = linkdata.entry(args.entry)?;
    let output = match args.format {
        Format::Bin => Output::Bytes(payload),
        Format::Hex => Output::Text(to_hex_text(&payload)),
        Format::Json => Output::Text(to_structured_text(&payload, args.entry, !args.typed_words)?),
    };
    write_output(output, args.out_path)
}

pub fn to_structured_text(payload: &[u8], entry: usize, hex_words: bool) -> Result<String, String> {
    let sections = parse_sections(payload)?;
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"entry\": {entry},\n"));
    out.push_str(&format!("  \"section_count\": {},\n", sections.len()));
    out.push_str("  \"sections\": [\n");
    write_sections(&mut out, payload, &sections, hex_words);
    out.push_str("  ]\n}\n");
    Ok(out)
}

#[derive(Clone, Debug)]
struct Section {
    index: usize,
    start: usize,
    end: usize,
    record_size: usize,
}

fn parse_sections(payload: &[u8]) -> Result<Vec<Section>, String> {
    let count = read_u32(payload, 0)? as usize;
    if count == 0 || count > 128 || 4 + count * 4 > payload.len() {
        return Ok(vec![Section {
            index: 0,
            start: 0,
            end: payload.len(),
            record_size: 0,
        }]);
    }

    let mut offsets = Vec::with_capacity(count);
    for index in 0..count {
        let offset = read_u32(payload, 4 + index * 4)? as usize;
        if offset > payload.len() {
            return Err(format!(
                "section {index} offset out of bounds: 0x{offset:x}"
            ));
        }
        offsets.push(offset);
    }

    let record_sizes = if count == MOVESET_RECORD_SIZES_18.len() {
        MOVESET_RECORD_SIZES_18.as_slice()
    } else {
        &[]
    };
    let mut sections = Vec::with_capacity(count);
    for index in 0..count {
        let start = offsets[index];
        let end = offsets
            .iter()
            .copied()
            .filter(|offset| *offset > start)
            .min()
            .unwrap_or(payload.len())
            .min(payload.len());
        let record_size = record_sizes.get(index).copied().unwrap_or(0);
        sections.push(Section {
            index,
            start,
            end,
            record_size,
        });
    }
    Ok(sections)
}

fn write_sections(out: &mut String, payload: &[u8], sections: &[Section], hex_words: bool) {
    for (position, section) in sections.iter().enumerate() {
        let last_section = position + 1 == sections.len();
        out.push_str("    {\n");
        out.push_str(&format!("      \"index\": {},\n", section.index));
        if uses_records(section) {
            out.push_str(&format!(
                "      \"record_size\": {},\n",
                section.record_size
            ));
            out.push_str("      \"records\": [\n");
        } else {
            out.push_str("      \"words\": [\n");
        }
        write_records(
            out,
            &payload[section.start..section.end],
            if uses_records(section) {
                section.record_size
            } else {
                0
            },
            hex_words,
        );
        out.push_str("      ]\n");
        out.push_str(if last_section { "    }\n" } else { "    },\n" });
    }
}

fn uses_records(section: &Section) -> bool {
    let len = section.end.saturating_sub(section.start);
    section.record_size > 0 && len > 0 && len.is_multiple_of(section.record_size)
}

fn write_records(out: &mut String, bytes: &[u8], record_size: usize, hex_words: bool) {
    let size = if record_size > 0 && bytes.len().is_multiple_of(record_size) {
        record_size
    } else {
        bytes.len().max(4)
    };
    for (index, record) in bytes.chunks(size).enumerate() {
        let last = (index + 1) * size >= bytes.len();
        let words = record
            .chunks(4)
            .filter(|chunk| chunk.len() == 4)
            .map(|chunk| format_word(u32::from_le_bytes(chunk.try_into().unwrap()), hex_words))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "        [{}]{}\n",
            words,
            if last { "" } else { "," }
        ));
    }
}

fn format_word(value: u32, hex_words: bool) -> String {
    if hex_words {
        return format!("\"0x{value:08x}\"");
    }
    match value {
        0 => "0".to_string(),
        0xffff_ffff => typed_word("i32", "-1", None),
        0xbf80_0000 => typed_word("f32", "-1.0", None),
        0x3f80_0000 => typed_word("f32", "1.0", None),
        0x42c8_0000 => typed_word("f32", "100.0", None),
        value if value < 1_000_000 => typed_word("u32", &value.to_string(), None),
        value => {
            let float = f32::from_bits(value);
            if float.is_finite() && float.abs() >= 0.001 && float.abs() <= 100_000.0 {
                typed_word("f32", &format_float(float), Some(format!("0x{value:08x}")))
            } else {
                typed_word("hex", &format!("\"0x{value:08x}\""), None)
            }
        }
    }
}

fn typed_word(key: &str, value: &str, hex: Option<String>) -> String {
    match hex {
        Some(hex) => format!("{{\"{key}\":{value},\"hex\":\"{hex}\"}}"),
        None => format!("{{\"{key}\":{value}}}"),
    }
}

fn format_float(value: f32) -> String {
    let text = format!("{value:?}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

pub fn to_hex_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    for (index, byte) in bytes.iter().enumerate() {
        if index > 0 {
            if index % 16 == 0 {
                out.push('\n');
            } else {
                out.push(' ');
            }
        }
        out.push_str(&format!("{byte:02x}"));
    }
    out.push('\n');
    out
}

fn write_output(output: Output, out_path: Option<PathBuf>) -> Result<(), String> {
    match (output, out_path) {
        (Output::Bytes(bytes), Some(path)) => fs::write(&path, bytes)
            .map_err(|error| format!("failed to write path={} error={error}", path.display())),
        (Output::Text(text), Some(path)) => fs::write(&path, text)
            .map_err(|error| format!("failed to write path={} error={error}", path.display())),
        (Output::Text(text), None) => {
            print!("{text}");
            Ok(())
        }
        (Output::Bytes(_), None) => Err("binary output requires --out".to_string()),
    }
}

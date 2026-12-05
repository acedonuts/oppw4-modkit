use std::{
    collections::BTreeMap,
    env,
    path::{Path, PathBuf},
    process,
};

use oppw4_modkit::{
    build::{apply, build, built_movesets, log_lines, BuildConfig, Layout},
    container::LinkData,
    ids,
    links::{check_entries, moveset_entries, Finding},
    recipe::{Recipe, SETTINGS_FILE},
    rows::{self, RowMod},
};
use oppw4_modkit_cli::{
    convert::{convert, mod_files, FullMod},
    dump::{run_dump, DumpArgs, DUMP_USAGE},
    view::{view, ViewArgs},
};

const DEFAULT_SHARED_ID: &str = "oppw4_shared_tables";

fn usage() -> String {
    format!(
        "usage:
  moveset-tool dump {DUMP_USAGE}
  moveset-tool view <LINKDATA_A.BIN> <0|3|17|19|50|67> [--where field=value]... [--json]
  moveset-tool build --linkdata <vanilla LINKDATA_A.BIN> --out <dir> [--single|--patch|--shared-mod [--shared-id id]] [--dry-run] [--allow-unresolved] <recipe.toml>...
  moveset-tool check --linkdata <LINKDATA_A.BIN> [--payload entry:file]... (all | <entry id> | <recipe.toml>)...
  moveset-tool ids <LINKDATA_A.BIN> [id]... [--free-from id [--count n] [--step n]]
  moveset-tool convert --linkdata <vanilla LINKDATA_A.BIN> (--report | --out <dir>) [--entry n] [--register-on name] <mod dir>
  moveset-tool apply --linkdata <vanilla LINKDATA_A.BIN> [--out <dir>] [--set [mod_id.]name=value]... <edits.toml>...

dump    one entry as json, hex or raw bytes
view    entry 0 (skills), 3 (costume lists), 17 (growth maps), 19 (the skill table), 50 (skill
        effect values) or 67 (form groups) with named fields
build   recipes -> one mod per recipe: its moveset plus its shared-table edits as [[row]] patches
        in its own edits.toml, merged by moveset_patcher at load (--shared-mod: the old layout, one mod
        per character plus one shared mod for entries 0, 17, 59-64 and 67; --single: one recipe -> one self-contained mod; --patch: one mod per recipe holding only
        its edits plus the CRCs of the vanilla entries they read, applied by moveset_patcher at load);
        shared mod id defaults to {DEFAULT_SHARED_ID}; each recipe's applied movesets then go through
        the link check, and a finding fails the build unless --allow-unresolved
check   link check (and each recipe's [[row]] edits, as apply checks them): rows naming a move with no section 1 record, an owner that is neither a move nor a
        section 0 w0, a slot with no section 0 row, a condition with no entry 66 row, or a section 0
        row linked to 0x5d7 (no move) on a slot a section 7 row targets or that vanilla never links
        to 0x5d7; checks the
        given entries (all: every moveset), with --payload bytes in place of the container's, and the
        movesets each recipe builds; exits 1 on any finding
ids     where each id is used in entries 59-64 and the movesets (68-267), or \"free\";
        --free-from lists the first --count unused ids from there in steps of --step
convert a full-entry mod folder -> an edits-only mod (mod.lua, mod.toml, edits.toml) in --out, proven
        byte for byte with apply; --report lists what changed per section and writes nothing
apply   runs the load-time apply the plugin runs on edits.toml files, prints its log, and writes
        entryN.bin to --out for every entry that differs from vanilla; exits 1 if a mod is refused;
        a mod with [[setting]] takes its values from the settings.toml next to its edits.toml, then
        from --set and the environment, as the plugin takes launch options (mod_id is the folder
        holding edits.toml)"
    )
}

fn main() {
    if let Err(error) = run(env::args().skip(1).collect()) {
        eprintln!("{error}");
        process::exit(1);
    }
}

fn run(mut args: Vec<String>) -> Result<(), String> {
    if args.is_empty() {
        return Err(usage());
    }
    let command = args.remove(0);
    match command.as_str() {
        "dump" => run_dump(DumpArgs::parse(args, &usage)?),
        "view" => run_view(args),
        "build" => run_build(args),
        "check" => run_check(args),
        "ids" => run_ids(args),
        "convert" => run_convert(args),
        "apply" => run_apply(args),
        "help" | "--help" | "-h" => {
            println!("{}", usage());
            Ok(())
        }
        _ => Err(usage()),
    }
}

fn run_view(args: Vec<String>) -> Result<(), String> {
    let mut args = args.into_iter();
    let (Some(path), Some(entry)) = (args.next(), args.next()) else {
        return Err(usage());
    };
    let entry = entry.parse::<usize>().map_err(|_| usage())?;
    let mut filters = Vec::new();
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--where" => {
                let spec = args.next().ok_or_else(usage)?;
                let (name, value) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("--where wants field=value, got {spec:?}"))?;
                filters.push((name.to_string(), parse_number(value)?));
            }
            "--json" => json = true,
            _ => return Err(usage()),
        }
    }
    let linkdata = LinkData::open(&PathBuf::from(path))?;
    print!(
        "{}",
        view(
            &linkdata,
            &ViewArgs {
                entry,
                filters,
                json
            }
        )?
    );
    Ok(())
}

fn run_build(args: Vec<String>) -> Result<(), String> {
    let mut args = args.into_iter();
    let mut linkdata = None;
    let mut out = None;
    let mut layout = Layout::Rows;
    let mut shared_id = DEFAULT_SHARED_ID.to_string();
    let mut dry_run = false;
    let mut allow_unresolved = false;
    let mut recipes = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--linkdata" => linkdata = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--out" | "-o" => out = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--single" => layout = Layout::Single,
            "--patch" => layout = Layout::Patch,
            "--shared-mod" => layout = Layout::Split,
            "--shared-id" => shared_id = args.next().ok_or_else(usage)?,
            "--dry-run" => dry_run = true,
            "--allow-unresolved" => allow_unresolved = true,
            flag if flag.starts_with('-') => return Err(usage()),
            path => recipes.push(Recipe::load(&PathBuf::from(path))?),
        }
    }
    let linkdata = LinkData::open(&linkdata.ok_or_else(usage)?)?;
    let result = build(&linkdata, &recipes, &BuildConfig { layout, shared_id })?;
    for line in &result.report {
        println!("{line}");
    }
    let mut unresolved = 0;
    for recipe in &recipes {
        let findings = check_recipe(&linkdata, &BTreeMap::new(), recipe)?;
        let label = if allow_unresolved { "warning" } else { "unresolved" };
        for finding in &findings {
            println!("{}: {label}: {finding}", recipe.info.id);
        }
        unresolved += findings.len();
    }
    if unresolved > 0 && !allow_unresolved {
        return Err(format!(
            "link check: {unresolved} unresolved row(s); nothing written (--allow-unresolved to build anyway)"
        ));
    }
    if dry_run {
        for module in &result.mods {
            println!("would write {}/ ({} files)", module.id, module.files.len());
        }
        return Ok(());
    }
    let out = out.ok_or_else(usage)?;
    result.write(&out)?;
    for module in &result.mods {
        for (name, bytes) in &module.files {
            println!(
                "wrote {} ({} bytes)",
                out.join(&module.id).join(name).display(),
                bytes.len()
            );
        }
    }
    Ok(())
}

fn run_check(args: Vec<String>) -> Result<(), String> {
    let mut args = args.into_iter();
    let mut linkdata = None;
    let mut payloads = BTreeMap::new();
    let mut targets = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--linkdata" => linkdata = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--payload" => {
                let spec = args.next().ok_or_else(usage)?;
                let (entry, path) = spec
                    .split_once(':')
                    .ok_or_else(|| format!("--payload wants entry:file, got {spec:?}"))?;
                let bytes = std::fs::read(path)
                    .map_err(|error| format!("failed to read {path}: {error}"))?;
                payloads.insert(parse_number(entry)? as usize, bytes);
            }
            flag if flag.starts_with('-') => return Err(usage()),
            target => targets.push(target.to_string()),
        }
    }
    if targets.is_empty() {
        return Err(usage());
    }
    let linkdata = LinkData::open(&linkdata.ok_or_else(usage)?)?;
    let mut entries = Vec::new();
    let mut findings = Vec::new();
    for target in &targets {
        if target == "all" {
            entries.extend(moveset_entries(&linkdata));
        } else if let Ok(entry) = parse_number(target) {
            entries.push(entry as usize);
        } else {
            let recipe = Recipe::load(&PathBuf::from(target))?;
            findings.extend(check_recipe(&linkdata, &payloads, &recipe)?);
        }
    }
    entries.sort_unstable();
    entries.dedup();
    let checked = entries.len();
    findings.extend(check_entries(&linkdata, &payloads, &entries)?);
    for finding in &findings {
        println!("{finding}");
    }
    if !findings.is_empty() {
        return Err(format!("link check: {} unresolved row(s)", findings.len()));
    }
    println!("link check: {checked} entries and {} recipe(s), no findings", targets.len() - targets.iter().filter(|t| *t == "all" || parse_number(t).is_ok()).count());
    Ok(())
}

/// The link findings in the moveset entries `recipe` builds, over `payloads`.
fn check_recipe(
    linkdata: &LinkData,
    payloads: &BTreeMap<usize, Vec<u8>>,
    recipe: &Recipe,
) -> Result<Vec<Finding>, String> {
    if !recipe.row.is_empty() || !recipe.need.is_empty() {
        let module = RowMod { id: &recipe.info.id, rows: &recipe.row, needs: &recipe.need };
        if let Some((_, reason)) = rows::apply_merged(linkdata, &[module]).refused.first() {
            return Err(format!("{}: row patches: {reason}", recipe.info.id));
        }
    }
    let mut merged = payloads.clone();
    let mut entries = Vec::new();
    for (entry, bytes) in built_movesets(linkdata, recipe)? {
        entries.push(entry);
        merged.insert(entry, bytes);
    }
    check_entries(linkdata, &merged, &entries)
}

fn run_ids(args: Vec<String>) -> Result<(), String> {
    let mut args = args.into_iter();
    let path = args.next().ok_or_else(usage)?;
    let mut ids = Vec::new();
    let mut free_from = None;
    let mut count = 10usize;
    let mut step = 1u32;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--free-from" => free_from = Some(parse_number(&args.next().ok_or_else(usage)?)?),
            "--count" => count = parse_number(&args.next().ok_or_else(usage)?)? as usize,
            "--step" => step = parse_number(&args.next().ok_or_else(usage)?)?,
            flag if flag.starts_with('-') => return Err(usage()),
            id => ids.push(parse_number(id)?),
        }
    }
    if ids.is_empty() && free_from.is_none() {
        return Err(usage());
    }
    let linkdata = LinkData::open(&PathBuf::from(path))?;
    for (id, places) in ids::find_uses(&linkdata, &ids)? {
        if places.is_empty() {
            println!("0x{id:x} free");
        } else {
            println!("0x{id:x} used in {} places:", places.len());
            for place in places {
                println!("    {place}");
            }
        }
    }
    if let Some(start) = free_from {
        for id in ids::free_ids(&linkdata, start, count, step)? {
            println!("0x{id:x} ({id}) free");
        }
    }
    Ok(())
}

fn run_convert(args: Vec<String>) -> Result<(), String> {
    let mut args = args.into_iter();
    let mut linkdata = None;
    let mut out = None;
    let mut report_only = false;
    let mut entry = None;
    let mut register_on = Vec::new();
    let mut dir = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--linkdata" => linkdata = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--out" | "-o" => out = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--report" => report_only = true,
            "--entry" => entry = Some(parse_number(&args.next().ok_or_else(usage)?)? as usize),
            "--register-on" => register_on.push(args.next().ok_or_else(usage)?),
            flag if flag.starts_with('-') => return Err(usage()),
            path if dir.is_none() => dir = Some(PathBuf::from(path)),
            _ => return Err(usage()),
        }
    }
    let dir = dir.ok_or_else(usage)?;
    if !report_only && out.is_none() {
        return Err(usage());
    }
    let linkdata = LinkData::open(&linkdata.ok_or_else(usage)?)?;
    let module = FullMod::load(&dir, entry, &register_on)?;
    let result = convert(&linkdata, &module)?;
    println!("{}: {}", module.id, dir.display());
    for line in &result.report {
        println!("{line}");
    }
    if !result.refusals.is_empty() {
        for refusal in &result.refusals {
            println!("not expressible: {refusal}");
        }
        if report_only {
            return Ok(());
        }
        return Err(format!(
            "{}: {} change(s) cannot be written as edits; no mod written",
            module.id,
            result.refusals.len()
        ));
    }
    if report_only {
        return Ok(());
    }
    for line in &result.proof {
        println!("proof: {line}");
    }
    if let Some(mismatch) = &result.mismatch {
        return Err(format!("proof failed: {mismatch}; no mod written"));
    }
    let edits = result.edits.as_deref().ok_or("no edits emitted")?;
    let out = out.ok_or_else(usage)?;
    std::fs::create_dir_all(&out)
        .map_err(|error| format!("failed to create {}: {error}", out.display()))?;
    for (name, bytes) in mod_files(&module, edits) {
        let path = out.join(&name);
        std::fs::write(&path, &bytes)
            .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
        println!("wrote {} ({} bytes)", path.display(), bytes.len());
    }
    Ok(())
}

fn run_apply(args: Vec<String>) -> Result<(), String> {
    let mut args = args.into_iter();
    let mut linkdata = None;
    let mut out = None;
    let mut paths = Vec::new();
    let mut sets = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--linkdata" => linkdata = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--out" | "-o" => out = Some(PathBuf::from(args.next().ok_or_else(usage)?)),
            "--set" => sets.push(args.next().filter(|set| set.contains('=')).ok_or_else(usage)?),
            flag if flag.starts_with('-') => return Err(usage()),
            path => paths.push(PathBuf::from(path)),
        }
    }
    if paths.is_empty() {
        return Err(usage());
    }
    let mut recipes = Vec::new();
    for path in &paths {
        recipes.extend(load_with_settings(path, &sets)?);
    }
    let linkdata = LinkData::open(&linkdata.ok_or_else(usage)?)?;
    let applied = apply(&linkdata, &recipes);
    for line in log_lines(&applied) {
        println!("{line}");
    }
    if let Some(out) = out {
        std::fs::create_dir_all(&out)
            .map_err(|error| format!("failed to create {}: {error}", out.display()))?;
        for (entry, bytes) in &applied.entries {
            if linkdata.entry(*entry)? == *bytes {
                continue;
            }
            let path = out.join(format!("entry{entry}.bin"));
            std::fs::write(&path, bytes)
                .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
            println!("wrote {} ({} bytes)", path.display(), bytes.len());
        }
    }
    if !applied.refused.is_empty() {
        return Err(format!("{} mod(s) refused", applied.refused.len()));
    }
    Ok(())
}

/// An edits file with the values of the settings file next to it, then the `--set` words and the
/// environment as launch options, as the plugin reads them; `None` when nothing is left to apply.
fn load_with_settings(path: &Path, sets: &[String]) -> Result<Option<Recipe>, String> {
    let mut recipe = Recipe::load(path)?;
    if !recipe.setting.is_empty() {
        switch_with_settings(&mut recipe, path, sets)?;
    }
    if recipe.changes_nothing() {
        println!("{}: nothing left to apply", recipe.info.id);
        return Ok(None);
    }
    Ok(Some(recipe))
}

fn switch_with_settings(recipe: &mut Recipe, path: &Path, sets: &[String]) -> Result<(), String> {
    let settings = path.with_file_name(SETTINGS_FILE);
    if settings.is_file() {
        let text = std::fs::read_to_string(&settings)
            .map_err(|error| format!("failed to read {}: {error}", settings.display()))?;
        for problem in recipe.apply_settings(&text) {
            println!("{}: {problem}", recipe.info.id);
        }
    }
    let mod_id = path
        .canonicalize()
        .ok()
        .and_then(|full| full.parent()?.file_name()?.to_str().map(str::to_string))
        .unwrap_or_default();
    for line in recipe.apply_launch_overrides(&mod_id, sets, |name| env::var(name).ok()) {
        println!("{}: {line}", recipe.info.id);
    }
    let values: Vec<String> = recipe.settings.iter().map(|(name, value)| format!("{name}={value}")).collect();
    println!("{}: settings {}", recipe.info.id, values.join(" "));
    for line in recipe.switch_off() {
        println!("{}: {line}", recipe.info.id);
    }
    Ok(())
}

fn parse_number(text: &str) -> Result<u32, String> {
    let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => text.parse::<u32>(),
    };
    parsed.map_err(|_| format!("{text:?} is not a number"))
}

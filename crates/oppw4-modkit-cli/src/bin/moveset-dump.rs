use std::{env, process};

use oppw4_modkit_cli::dump::{run_dump, DumpArgs, DUMP_USAGE};

fn main() {
    let usage = || format!("usage: moveset-dump {DUMP_USAGE}");
    if let Err(error) = DumpArgs::parse(env::args().skip(1).collect(), &usage).and_then(run_dump) {
        eprintln!("{error}");
        process::exit(1);
    }
}

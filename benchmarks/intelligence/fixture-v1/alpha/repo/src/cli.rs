//! Command-line handling.

use crate::{legacy_csv, pipeline, report};

/// Runs the command line and returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("usage: ordermill <batch-file> [--legacy] [--summary]");
        return 2;
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("read {path}: {err}");
            return 1;
        }
    };
    let orders = if args.iter().any(|a| a == "--legacy") {
        legacy_csv::import_legacy_csv(&text)
    } else {
        pipeline::process_batch(&text)
    };
    match orders {
        Ok(orders) => {
            if args.iter().any(|a| a == "--summary") {
                println!("{}", report::summarize(&orders));
            }
            0
        }
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

//! Command-line handling.

use crate::{pipeline, report};

/// Runs the command line and returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let Some(path) = args.first() else {
        eprintln!("usage: ordermill <batch-file> [--summary]");
        return 2;
    };
    if args.iter().any(|a| a == "--legacy") {
        eprintln!("--legacy was removed; convert the file to sku|quantity|unit_price_cents");
        return 2;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("read {path}: {err}");
            return 1;
        }
    };
    match pipeline::process_batch(&text) {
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

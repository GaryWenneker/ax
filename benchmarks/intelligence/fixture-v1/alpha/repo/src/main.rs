//! Binary entry point of ordermill.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = ordermill::cli::run(&args);
    std::process::exit(code);
}

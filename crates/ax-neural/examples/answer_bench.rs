//! Times the answer model on a real prompt: time to the first token, total time and the
//! engine's own counts (prompt tokens, prefill and decode speed, with AX_ANSWER_TRACE=1).
//!
//! cargo run --release -p ax-neural --features neural-answer --example answer_bench -- \
//!     <history.json> "<question>" [earlier.json] [max_tokens] [runs]
//!
//! history.json is an `ax_history` answer (`{days:[...]}`); earlier.json the chat so far
//! (`[{role, text}]`) for a follow-up.

#[cfg(feature = "neural-answer")]
fn main() {
    use ax_neural::semantic::answer_model as am;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    let args: Vec<String> = std::env::args().collect();
    let history: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&args[1]).expect("history file"))
            .expect("history json");
    let question = args
        .get(2)
        .cloned()
        .unwrap_or_else(|| "wat deed je gisteren".into());
    let earlier: Option<serde_json::Value> = args
        .get(3)
        .filter(|p| !p.is_empty() && *p != "-")
        .map(|p| serde_json::from_str(&std::fs::read_to_string(p).expect("earlier")).unwrap());
    let max_tokens: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(400);
    let runs: usize = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(2);

    let t = Instant::now();
    am::load_now().expect("load");
    eprintln!("load+system prefix: {} ms", t.elapsed().as_millis());

    if let Some(first) = earlier.as_ref().and_then(|e| e[0]["text"].as_str()) {
        // A follow-up: the chat's first question goes first, as in AX Admin.
        let user = am::answer_request(first, Some(&history), None, None);
        let stop = AtomicBool::new(false);
        let t = Instant::now();
        am::generate_blocking(am::SYSTEM_PROMPT, &user, max_tokens, &mut |_| {}, &stop).unwrap();
        eprintln!("first question: {} ms", t.elapsed().as_millis());
    }
    let user = am::answer_request(&question, Some(&history), None, earlier.as_ref());
    eprintln!("user turn: {} chars", user.len());
    for run in 0..runs {
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        let mut first: Option<u128> = None;
        let mut text = String::new();
        let mut on_text = |piece: &str| {
            if first.is_none() {
                first = Some(start.elapsed().as_millis());
            }
            text.push_str(piece);
        };
        am::generate_blocking(am::SYSTEM_PROMPT, &user, max_tokens, &mut on_text, &stop)
            .expect("generate");
        println!(
            "run {run}: ttft {} ms, total {} ms, {} chars\n{text}\n---",
            first.unwrap_or(0),
            start.elapsed().as_millis(),
            text.len()
        );
    }
}

#[cfg(not(feature = "neural-answer"))]
fn main() {
    eprintln!("build with --features neural-answer");
}

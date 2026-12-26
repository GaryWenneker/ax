//! EXPERIMENT, not for main. A process whose threads end at the moment it exits.
//!
//! Built alone: `rustc -O -C debuginfo=1 scripts/exit_race.rs`. It uses the
//! standard library only, so the question it answers is about the platform and
//! not about ax: does a process stay when its threads are ending while the main
//! thread exits?
//!
//! `exit_race <mode> <threads> <delay_ns> <drop_ns>`
//!
//! - `race`: Rust threads return together, and the main thread returns `delay_ns`
//!   later without waiting for them.
//! - `join`: the same, and the main thread joins them first (control).
//! - `park`: the threads stay parked, so none is ending at the exit (control).
//! - `raw`: threads made with `CreateThread`, which the standard library does not
//!   know and which hold no per-thread data (control, Windows).
//! - `rawfls`: the same, each with a value in a fiber-local slot of its own, so
//!   Windows has per-thread clean-up to do and the standard library has none
//!   (Windows).
//!
//! `drop_ns` is how long each Rust thread's thread-local destructor runs.
//!
//! It prints `ready` when every thread is waiting and `done` right before the
//! main function returns.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

static DROP_NS: AtomicU64 = AtomicU64::new(0);

fn spin(ns: u64) {
    if ns == 0 {
        return;
    }
    let from = Instant::now();
    while from.elapsed() < Duration::from_nanos(ns) {
        std::hint::spin_loop();
    }
}

/// A thread-local with a destructor, so the standard library has clean-up to do
/// when the thread ends.
struct Kept(u64);

impl Drop for Kept {
    fn drop(&mut self) {
        std::hint::black_box(self.0);
        spin(DROP_NS.load(Ordering::Relaxed));
    }
}

thread_local! {
    static KEPT: Kept = const { Kept(7) };
}

fn say(word: &str) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{word}");
    let _ = out.flush();
}

fn rust_threads(mode: &str, threads: usize, delay_ns: u64) {
    let gate = Arc::new(Barrier::new(threads + 1));
    let waiting = Arc::new(AtomicUsize::new(0));
    let park = mode == "park";
    let mut handles = Vec::with_capacity(threads);
    for _ in 0..threads {
        let gate = gate.clone();
        let waiting = waiting.clone();
        handles.push(std::thread::spawn(move || {
            KEPT.with(|kept| {
                std::hint::black_box(kept.0);
            });
            waiting.fetch_add(1, Ordering::SeqCst);
            gate.wait();
            if park {
                loop {
                    std::thread::park();
                }
            }
        }));
    }
    while waiting.load(Ordering::SeqCst) < threads {
        std::thread::yield_now();
    }
    say("ready");
    gate.wait();
    if mode == "join" {
        for handle in handles {
            handle.join().unwrap();
        }
    } else {
        spin(delay_ns);
    }
}

#[cfg(windows)]
mod raw {
    use super::{say, spin};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateThread(
            attributes: *const c_void,
            stack_size: usize,
            start: unsafe extern "system" fn(*mut c_void) -> u32,
            parameter: *mut c_void,
            flags: u32,
            thread_id: *mut u32,
        ) -> *mut c_void;
        fn FlsAlloc(callback: Option<unsafe extern "system" fn(*const c_void)>) -> u32;
        fn FlsSetValue(index: u32, data: *const c_void) -> i32;
        fn SwitchToThread() -> i32;
    }

    static GO: AtomicBool = AtomicBool::new(false);
    static WAITING: AtomicUsize = AtomicUsize::new(0);
    /// `u32::MAX` when the threads hold no fiber-local value.
    static SLOT: AtomicU32 = AtomicU32::new(u32::MAX);

    unsafe extern "system" fn nothing(_value: *const c_void) {}

    unsafe extern "system" fn body(_parameter: *mut c_void) -> u32 {
        let slot = SLOT.load(Ordering::Relaxed);
        if slot != u32::MAX {
            unsafe { FlsSetValue(slot, std::ptr::without_provenance(1)) };
        }
        WAITING.fetch_add(1, Ordering::SeqCst);
        while !GO.load(Ordering::Acquire) {
            unsafe { SwitchToThread() };
        }
        0
    }

    pub fn run(with_slot: bool, threads: usize, delay_ns: u64) {
        if with_slot {
            let slot = unsafe { FlsAlloc(Some(nothing)) };
            assert_ne!(slot, u32::MAX, "no fiber-local slot");
            SLOT.store(slot, Ordering::Relaxed);
        }
        for _ in 0..threads {
            let handle = unsafe {
                CreateThread(
                    std::ptr::null(),
                    0,
                    body,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                )
            };
            assert!(!handle.is_null(), "no thread");
        }
        while WAITING.load(Ordering::SeqCst) < threads {
            unsafe { SwitchToThread() };
        }
        say("ready");
        GO.store(true, Ordering::Release);
        spin(delay_ns);
    }
}

#[cfg(not(windows))]
mod raw {
    pub fn run(_with_slot: bool, _threads: usize, _delay_ns: u64) {
        panic!("the raw modes are for Windows");
    }
}

static STAY: AtomicBool = AtomicBool::new(false);

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let mode = arguments.get(1).map(String::as_str).unwrap_or("race");
    let number = |at: usize, otherwise: u64| -> u64 {
        arguments
            .get(at)
            .and_then(|text| text.parse().ok())
            .unwrap_or(otherwise)
    };
    let threads = number(2, 32) as usize;
    let delay_ns = number(3, 0);
    DROP_NS.store(number(4, 0), Ordering::Relaxed);
    match mode {
        "race" | "join" | "park" => rust_threads(mode, threads, delay_ns),
        "raw" => raw::run(false, threads, delay_ns),
        "rawfls" => raw::run(true, threads, delay_ns),
        // Stays for a minute: the capture check of the script.
        "stay" => {
            STAY.store(true, Ordering::Relaxed);
            say("ready");
            std::thread::sleep(Duration::from_secs(60));
        }
        other => panic!("unknown mode {other}"),
    }
    say("done");
}

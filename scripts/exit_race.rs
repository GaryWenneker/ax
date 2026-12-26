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
//! - `storm <threads> <delay_ns> <drop_ns> <parts> <return|exit>`: what the loader
//!   of Windows has to order while the process exits. `parts` is a set of
//!   letters: `e` threads that return one after another over 3 ms, `s` two
//!   threads that keep starting short threads, `l` a thread that keeps loading
//!   and unloading a library (Windows), `h` three threads that keep allocating
//!   and freeing while the main thread has memory of its own to free at the exit,
//!   `n` an open socket. `exit` ends with `std::process::exit`, `return` by
//!   returning from the main function.
//! - `fls <threads>`: threads that keep making and removing a fiber-local slot, so
//!   one of them is often inside the lock around per-thread data when the process
//!   stops it (Windows).
//! - `orphan`: a thread holds a lock for good, and a destructor of the main
//!   thread wants it. On Windows the destructor runs after the thread was
//!   stopped; elsewhere the thread is still there, so the process stays by design.
//!
//! `drop_ns` is how long each Rust thread's thread-local destructor runs.
//!
//! It prints `ready` when every thread is waiting and `done` right before the
//! main function returns.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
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
        fn FlsFree(index: u32) -> i32;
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

    unsafe extern "system" fn slots(_parameter: *mut c_void) -> u32 {
        WAITING.fetch_add(1, Ordering::SeqCst);
        loop {
            let slot = unsafe { FlsAlloc(Some(nothing)) };
            if slot != u32::MAX {
                unsafe {
                    FlsSetValue(slot, std::ptr::without_provenance(1));
                    FlsFree(slot);
                }
            }
        }
    }

    /// Threads that make and remove a fiber-local slot for as long as the process
    /// lives.
    pub fn slot_loop(threads: usize, delay_ns: u64) {
        for _ in 0..threads {
            let handle = unsafe {
                CreateThread(
                    std::ptr::null(),
                    0,
                    slots,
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
        spin(delay_ns);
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

    pub fn slot_loop(_threads: usize, _delay_ns: u64) {
        panic!("the fls mode is for Windows");
    }
}

#[cfg(windows)]
mod library {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    /// Loads and unloads two small system libraries, for as long as the process
    /// lives.
    pub fn churn() {
        let names = ["version.dll", "wsock32.dll"]
            .map(|name| name.encode_utf16().chain(Some(0)).collect::<Vec<u16>>());
        let mut round = 0usize;
        loop {
            let module = unsafe { LoadLibraryW(names[round % names.len()].as_ptr()) };
            if !module.is_null() {
                unsafe { FreeLibrary(module) };
            }
            round += 1;
        }
    }
}

#[cfg(not(windows))]
mod library {
    pub fn churn() {
        loop {
            std::thread::park();
        }
    }
}

/// Memory the main thread frees in a thread-local destructor, so at the exit.
struct Blocks(std::cell::RefCell<Vec<Vec<u8>>>);

thread_local! {
    static BLOCKS: Blocks = const { Blocks(std::cell::RefCell::new(Vec::new())) };
}

fn next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// 16 bytes to 64 KB, most of them small.
fn block(state: &mut u64) -> Vec<u8> {
    let size = match next(state) % 16 {
        0 => 4096 + next(state) % 61_440,
        1..=4 => 256 + next(state) % 3840,
        _ => 16 + next(state) % 240,
    };
    let mut block = Vec::with_capacity(size as usize);
    block.push(size as u8);
    block
}

/// Allocates and frees for as long as the process lives.
fn heap_churn(seed: u64) {
    let mut state = seed;
    let mut ring: Vec<Vec<u8>> = (0..64).map(|_| block(&mut state)).collect();
    loop {
        let at = (next(&mut state) % 64) as usize;
        ring[at] = block(&mut state);
        std::hint::black_box(&ring[at]);
    }
}

static HELD: Mutex<()> = Mutex::new(());
static LOCKED: AtomicBool = AtomicBool::new(false);

struct TakesTheLock;

impl Drop for TakesTheLock {
    fn drop(&mut self) {
        let guard = HELD.lock();
        std::hint::black_box(&guard);
    }
}

thread_local! {
    static AT_EXIT: TakesTheLock = const { TakesTheLock };
}

fn orphan(delay_ns: u64) {
    AT_EXIT.with(|at_exit| {
        std::hint::black_box(at_exit);
    });
    std::thread::spawn(|| {
        let guard = HELD.lock().unwrap();
        LOCKED.store(true, Ordering::SeqCst);
        loop {
            std::thread::park();
            std::hint::black_box(&guard);
        }
    });
    while !LOCKED.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    say("ready");
    spin(delay_ns);
}

fn storm(threads: usize, delay_ns: u64, parts: &str) {
    if parts.contains('n') {
        // Kept open until the process ends, as a test with a runtime has it.
        std::mem::forget(std::net::UdpSocket::bind("127.0.0.1:0"));
    }
    let returning = if parts.contains('e') { threads } else { 0 };
    let gate = Arc::new(Barrier::new(returning + 1));
    let waiting = Arc::new(AtomicUsize::new(0));
    for index in 0..returning {
        let gate = gate.clone();
        let waiting = waiting.clone();
        std::thread::spawn(move || {
            KEPT.with(|kept| {
                std::hint::black_box(kept.0);
            });
            waiting.fetch_add(1, Ordering::SeqCst);
            gate.wait();
            // One after another, over 3 ms.
            spin(index as u64 * 3_000_000 / returning as u64);
        });
    }
    if parts.contains('s') {
        for _ in 0..2 {
            std::thread::spawn(|| {
                loop {
                    let _ = std::thread::Builder::new().stack_size(64 * 1024).spawn(|| {
                        KEPT.with(|kept| {
                            std::hint::black_box(kept.0);
                        });
                    });
                    std::thread::yield_now();
                }
            });
        }
    }
    if parts.contains('l') {
        std::thread::spawn(library::churn);
    }
    if parts.contains('h') {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        BLOCKS.with(|blocks| {
            let mut blocks = blocks.0.borrow_mut();
            for _ in 0..200 {
                blocks.push(block(&mut state));
            }
        });
        for seed in 1..=3u64 {
            std::thread::spawn(move || heap_churn(seed.wrapping_mul(0x2545_F491_4F6C_DD1D)));
        }
    }
    while waiting.load(Ordering::SeqCst) < returning {
        std::thread::yield_now();
    }
    say("ready");
    gate.wait();
    spin(delay_ns);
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
        "fls" => {
            // The main thread has per-thread data of its own to clean at the exit.
            KEPT.with(|kept| {
                std::hint::black_box(kept.0);
            });
            raw::slot_loop(threads, delay_ns);
        }
        "orphan" => orphan(delay_ns),
        "storm" => {
            let parts = arguments.get(5).map(String::as_str).unwrap_or("esl");
            storm(threads, delay_ns, parts);
            if arguments.get(6).map(String::as_str) == Some("exit") {
                say("done");
                std::process::exit(0);
            }
        }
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

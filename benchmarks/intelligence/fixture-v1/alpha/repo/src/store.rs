//! Appends encoded orders to the spool.

use std::cell::RefCell;

use crate::pipeline::Order;
use crate::{codec, retry};

thread_local! {
    /// The spool: every frame written so far.
    static SPOOL: RefCell<Vec<u8>> = RefCell::new(Vec::new());
}

/// Encodes `order` and appends it to the spool, with retries.
pub fn save_order(order: &Order) -> Result<(), String> {
    let frame = codec::encode_order(order);
    retry::with_retry(|| append_frame(&frame))
}

fn append_frame(frame: &[u8]) -> Result<(), String> {
    if frame.is_empty() {
        return Err("empty frame".into());
    }
    SPOOL.with(|spool| spool.borrow_mut().extend_from_slice(frame));
    Ok(())
}

//! Framed binary encoding of an order.
//!
//! Frame: 4-byte big-endian payload length, payload, 2-byte checksum.
//! Payload: `sku|quantity|total_cents` in UTF-8.

use crate::pipeline::Order;

/// Encodes one order as a frame.
pub fn encode_order(order: &Order) -> Vec<u8> {
    let payload = format!(
        "{}|{}|{}",
        order.record.sku, order.record.quantity, order.total_cents
    );
    let bytes = payload.as_bytes();
    let mut frame = Vec::with_capacity(bytes.len() + 6);
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    frame.extend_from_slice(&checksum(bytes).to_be_bytes());
    frame
}

/// Sum of the bytes modulo 65521.
fn checksum(bytes: &[u8]) -> u16 {
    let sum: u64 = bytes.iter().map(|&b| u64::from(b)).sum();
    (sum % 65_521) as u16
}

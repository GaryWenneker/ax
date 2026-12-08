//! ordermill: a small order-batch pipeline.

pub mod cli;
pub mod codec;
pub mod config;
pub mod discount;
pub mod legacy_csv;
pub mod parser;
pub mod pipeline;
pub mod pricing;
pub mod report;
pub mod retry;
pub mod store;
pub mod tax;
pub mod util;
pub mod validate;

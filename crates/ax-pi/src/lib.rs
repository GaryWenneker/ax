//! Pi execution stays in Pi. This crate observes that run and advises Ax context.

mod context;
mod economics;
mod events;
mod integration;
mod report;
mod store;
mod types;

pub use context::ContextCache;
pub use economics::display_amount;
pub use integration::{
    create_pi_integration, note_read_guard, read_advice, read_economics, read_guard_ids,
    read_optimization, PiError, PiIntegration, PiOptions,
};
pub use report::apply_display_currency;
pub use report::{
    advice_report, format_economics, format_optimization, merge_advice, EconomicsReport,
    OptimizationGroup, OptimizationReport, SOURCE_AGENT_RUNTIME,
};
pub use types::*;

use ordermill::parser::Record;
use ordermill::{pipeline, pricing};

#[test]
fn prices_discount_before_tax() {
    let record = Record {
        sku: "TEA-01".into(),
        quantity: 10,
        unit_price_cents: 1_000,
    };
    // gross 10_000 -> 2% discount -> 9_800 -> 21% tax (truncated) -> 11_858
    assert_eq!(pricing::compute_total(&record), 11_858);
}

#[test]
fn rejects_a_record_above_the_quantity_limit() {
    let err = pipeline::process_batch("TEA-01|401|100").unwrap_err();
    assert!(err.contains("above limit 400"));
}

use crate::invoice::Invoice;
use crate::ledger::correct;
use crate::money::Cents;
use crate::search::recorded_amount;

pub fn month_end(invoices: &mut [Invoice]) -> Cents {
    for invoice in invoices.iter_mut() {
        if !invoice.paid { invoice.charge(); }
    }
    recorded_amount(&[])
}

pub fn refund(invoice: &Invoice) -> u64 { correct(invoice.id, Cents(-invoice.amount.0)) }

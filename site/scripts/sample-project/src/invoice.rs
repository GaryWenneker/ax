use crate::ledger::record_payment;
use crate::money::Cents;

/// An invoice with its amount in cents.
pub struct Invoice { pub id: u64, pub amount: Cents, pub paid: bool }

impl Invoice {
    pub fn new(id: u64, amount: Cents) -> Self { Self { id, amount, paid: false } }

    /// Charge the recorded amount and write it to the ledger.
    pub fn charge(&mut self) -> u64 {
        self.paid = true;
        record_payment(self.id, self.amount)
    }
}

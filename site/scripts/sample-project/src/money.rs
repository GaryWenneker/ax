/// Money in cents, never in floating point euros.
#[derive(Clone, Copy)]
pub struct Cents(pub i64);

impl Cents {
    pub fn from_euros(euros: i64) -> Self { Cents(euros * 100) }
    pub fn add(self, other: Cents) -> Cents { Cents(self.0 + other.0) }
}

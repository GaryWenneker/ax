//! Small helpers shared by several modules.

/// Splits `line` on `sep` and trims each field.
pub fn trim_fields(line: &str, sep: char) -> Vec<String> {
    line.split(sep).map(|f| f.trim().to_string()).collect()
}

/// True when `s` is empty or only whitespace.
pub fn is_blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// `numer / denom`, rounded half to even.
pub fn round_half_even(numer: u64, denom: u64) -> u64 {
    let quotient = numer / denom;
    let remainder = numer % denom;
    let twice = remainder * 2;
    if twice > denom || (twice == denom && quotient % 2 == 1) {
        quotient + 1
    } else {
        quotient
    }
}

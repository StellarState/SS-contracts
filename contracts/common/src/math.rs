//! Checked basis point arithmetic with explicit rounding.

/// 100% expressed in basis points.
pub const BPS_DENOMINATOR: i128 = 10_000;

/// How a fractional result is rounded to a whole unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rounding {
    /// Truncate toward zero (plain integer division).
    Down,
    /// Round any remainder up to the next unit.
    Up,
}

/// Returns `amount * bps / 10_000` with the given rounding, or `None` on
/// overflow. `amount` and `bps` are expected to be non-negative.
pub fn mul_bps(amount: i128, bps: i128, rounding: Rounding) -> Option<i128> {
    let product = amount.checked_mul(bps)?;
    let quotient = product / BPS_DENOMINATOR;
    match rounding {
        Rounding::Down => Some(quotient),
        Rounding::Up if product % BPS_DENOMINATOR > 0 => quotient.checked_add(1),
        Rounding::Up => Some(quotient),
    }
}

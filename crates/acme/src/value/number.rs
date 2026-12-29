//! A number, with what ACME remembers about where it came from.

/// How much a number is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Amount {
    /// Not known yet, because it depends on a symbol that has no value.
    Undefined,
    /// A whole number.
    Integer(i32),
    /// A number with a decimal point, even if nothing is after it.
    Decimal(f64),
}

/// A number, and what helps ACME to choose between short and long addresses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    pub(super) amount: Amount,
    pub(super) size: Option<u8>,
    pub(super) fits_byte: bool,
    pub(super) was_undefined: bool,
    pub(super) address_count: i32,
}

impl Number {
    /// The number that a symbol has before the program gives it one.
    pub const UNDEFINED: Self = Self {
        was_undefined: true,
        ..Self::new(Amount::Undefined)
    };

    /// A number that nothing else is known about.
    #[must_use]
    pub const fn new(amount: Amount) -> Self {
        Self {
            amount,
            size: None,
            fits_byte: false,
            was_undefined: false,
            address_count: 0,
        }
    }

    /// Returns the number with a size, from 1 to 3 bytes. A program gives one with the zeros
    /// in `$0012`, or with a `+2`.
    #[must_use]
    pub fn with_size(self, size: Option<u8>) -> Self {
        let size = size.filter(|size| (1..=3).contains(size));
        Self { size, ..self }
    }

    /// Returns the number as an address, which every label is.
    #[must_use]
    pub fn as_address(self) -> Self {
        Self {
            address_count: 1,
            ..self
        }
    }

    /// Gives a symbol's number a new value, as `number_assign` in ACME does. Returns whether
    /// the symbol had another value, and `can_change` does not allow it.
    pub(crate) fn assign(&mut self, new: Self, can_change: bool) -> bool {
        let old = *self;
        let old_fits_byte = old.fits_byte && !can_change;
        *self = Self {
            size: old.size.or(new.size),
            fits_byte: old_fits_byte || (new.fits_byte && !old.was_undefined),
            was_undefined: old.was_undefined || new.was_undefined,
            ..new
        };
        !can_change && old.differs(&new)
    }

    /// Returns the number that `!for` starts with.
    pub(crate) fn counter(value: i32, address_count: i32) -> Self {
        Self {
            address_count,
            ..Self::from(value)
        }
    }

    /// Returns the same number, but not known.
    pub(crate) fn forget(self) -> Self {
        Self {
            amount: Amount::Undefined,
            ..self
        }
    }

    /// Returns the same number with another amount.
    pub(crate) fn with_integer(self, value: i32) -> Self {
        Self {
            amount: Amount::Integer(value),
            ..self
        }
    }

    /// Returns how much it is.
    #[must_use]
    pub fn amount(&self) -> Amount {
        self.amount
    }

    /// Whether the number is known.
    #[must_use]
    pub fn is_defined(&self) -> bool {
        self.amount != Amount::Undefined
    }

    /// Returns the size that the program gives the number, from 1 to 3 bytes.
    #[must_use]
    pub fn size(&self) -> Option<u8> {
        self.size
    }

    /// Whether the number must fit in a byte, even if it is not known yet, as `<label` does.
    #[must_use]
    pub fn fits_byte(&self) -> bool {
        self.fits_byte
    }

    /// Whether the number ever depended on a symbol that had no value. ACME then uses a long
    /// address, so that the address after it does not change.
    #[must_use]
    pub fn was_undefined(&self) -> bool {
        self.was_undefined
    }

    /// Returns how many addresses are in the number. A label has one. The distance between two
    /// labels has none, and their sum has two.
    #[must_use]
    pub fn address_count(&self) -> i32 {
        self.address_count
    }

    /// Returns the whole number. A decimal loses what is after its point. A number that is not
    /// known gives 0.
    #[must_use]
    pub fn to_integer(&self) -> i32 {
        match self.amount {
            Amount::Undefined => 0,
            Amount::Integer(number) => number,
            Amount::Decimal(number) => whole(number),
        }
    }

    /// Returns the number without what is after its decimal point.
    #[must_use]
    pub fn to_whole(self) -> Self {
        match self.amount {
            Amount::Decimal(number) => Self {
                amount: Amount::Integer(whole(number)),
                ..self
            },
            _ => self,
        }
    }

    #[expect(clippy::float_cmp, reason = "ACME compares its decimals exactly")]
    pub(super) fn differs(&self, other: &Self) -> bool {
        match (self.amount, other.amount) {
            (Amount::Undefined, _) | (_, Amount::Undefined) => false,
            (Amount::Integer(a), Amount::Integer(b)) => a != b,
            (Amount::Integer(a), Amount::Decimal(b)) => f64::from(a) != b,
            (Amount::Decimal(a), Amount::Integer(b)) => a != f64::from(b),
            (Amount::Decimal(a), Amount::Decimal(b)) => a != b,
        }
    }
}

/// Drops what is after the point. A decimal that is too big gives the biggest whole number.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a cast does what ACME's build for ARM does"
)]
pub(super) fn whole(number: f64) -> i32 {
    number as i32
}

impl From<i32> for Number {
    fn from(value: i32) -> Self {
        Self::new(Amount::Integer(value))
    }
}

impl From<f64> for Number {
    fn from(value: f64) -> Self {
        Self::new(Amount::Decimal(value))
    }
}

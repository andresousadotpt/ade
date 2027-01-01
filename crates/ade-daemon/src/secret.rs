//! A value that nobody may read by accident. It cannot be printed and cannot be turned into JSON,
//! because it has neither `Debug` nor `Display` nor `Serialize`. It is wiped from memory when it is
//! dropped.
//!
//! Copies that this program does not control are not wiped: what the system still holds of a
//! request, and the environment of a command that runs.

use serde::{Deserialize, Deserializer};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// The longest value, in bytes.
pub const MAX_VALUE: usize = 32 * 1024;

pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }

    /// Takes as long for a wrong value as for the right one of the same length.
    pub fn is_same(&self, other: &Self) -> bool {
        self.0.as_bytes().ct_eq(other.0.as_bytes()).into()
    }

    /// The value itself. Every use of this must be easy to find, so there is no other way.
    pub fn reveal(&self) -> &str {
        &self.0
    }

    /// Checks what a user typed. The error never repeats any of it.
    pub fn check(&self) -> Result<(), &'static str> {
        match self.0.len() {
            0 => Err("The value is empty"),
            1..=MAX_VALUE if self.0.contains('\0') => {
                Err("A value cannot contain a zero character")
            }
            1..=MAX_VALUE => Ok(()),
            _ => Err("The value is longer than 32 KiB"),
        }
    }
}

/// The errors of this can repeat what stands in the place of the value, such as a number. So
/// whoever reads a request with a secret must throw the error away.
impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Does not compile when the type gets one of these traits: then there are two ways to read
    /// `_`, and the compiler cannot choose.
    #[test]
    fn a_secret_should_have_no_way_to_be_shown() {
        trait Hidden<Marker> {
            fn is_hidden() -> bool {
                true
            }
        }
        struct Printed;
        struct Shown;
        struct Written;
        struct Copied;
        impl<T: ?Sized> Hidden<()> for T {}
        impl<T: ?Sized + std::fmt::Debug> Hidden<Printed> for T {}
        impl<T: ?Sized + std::fmt::Display> Hidden<Shown> for T {}
        impl<T: ?Sized + serde::Serialize> Hidden<Written> for T {}
        impl<T: Clone> Hidden<Copied> for T {}
        assert!(<Secret as Hidden<_>>::is_hidden());
    }

    #[test]
    fn values_should_have_limits() {
        let check = |value: &str| Secret::new(value.to_owned()).check().is_ok();
        assert!(check("x") && check("a\nb") && check(&"x".repeat(MAX_VALUE)));
        assert!(!check("") && !check("a\0b") && !check(&"x".repeat(MAX_VALUE + 1)));
    }
}

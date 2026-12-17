//! Package versions and version requirements.
//!
//! Versions are `MAJOR.MINOR.PATCH` with unsigned integers. Pre-release tags
//! and build metadata are not supported.
//!
//! Requirement syntax: a comma-separated list of comparators that must all
//! match. A comparator is an operator followed by a version:
//!
//! | Operator | Meaning |
//! |---|---|
//! | `=` or none | exactly this version |
//! | `>` `>=` `<` `<=` | ordering |
//! | `^1.2.3` | `>=1.2.3` and below the next incompatible version (`2.0.0`; for `0.x` the next minor; for `0.0.x` the next patch) |
//! | `~1.2.3` | `>=1.2.3` and `<1.3.0` |
//!
//! `*` or an empty string matches every version. Partial versions in a
//! requirement (`1.2`) are padded with zeros.

use std::fmt;
use std::str::FromStr;

use crate::error::PkgError;

/// A package version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Incompatible API changes.
    pub major: u64,
    /// Backwards-compatible additions.
    pub minor: u64,
    /// Backwards-compatible fixes.
    pub patch: u64,
}

impl Version {
    /// Creates a version.
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses one to three components, padding missing ones with zero.
    fn parse_partial(text: &str) -> Result<Self, PkgError> {
        let invalid = || PkgError::InvalidVersion(text.to_string());
        let parts: Vec<&str> = text.split('.').collect();
        if parts.is_empty() || parts.len() > 3 {
            return Err(invalid());
        }
        let mut numbers = [0u64; 3];
        for (slot, part) in numbers.iter_mut().zip(&parts) {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(invalid());
            }
            *slot = part.parse().map_err(|_| invalid())?;
        }
        Ok(Self::new(numbers[0], numbers[1], numbers[2]))
    }
}

impl FromStr for Version {
    type Err = PkgError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.split('.').count() != 3 {
            return Err(PkgError::InvalidVersion(text.to_string()));
        }
        Self::parse_partial(text)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operator {
    Exact,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
    Caret,
    Tilde,
}

impl Operator {
    fn symbol(self) -> &'static str {
        match self {
            Self::Exact => "=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Caret => "^",
            Self::Tilde => "~",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Comparator {
    operator: Operator,
    version: Version,
}

impl Comparator {
    fn parse(text: &str) -> Result<Self, PkgError> {
        const OPERATORS: [(&str, Operator); 7] = [
            (">=", Operator::GreaterEqual),
            ("<=", Operator::LessEqual),
            (">", Operator::Greater),
            ("<", Operator::Less),
            ("=", Operator::Exact),
            ("^", Operator::Caret),
            ("~", Operator::Tilde),
        ];
        let text = text.trim();
        let (operator, rest) = OPERATORS
            .iter()
            .find_map(|(symbol, operator)| text.strip_prefix(symbol).map(|rest| (*operator, rest)))
            .unwrap_or((Operator::Exact, text));
        let version = Version::parse_partial(rest.trim())
            .map_err(|_| PkgError::InvalidRequirement(text.to_string()))?;
        Ok(Self { operator, version })
    }

    fn matches(&self, candidate: &Version) -> bool {
        let base = &self.version;
        match self.operator {
            Operator::Exact => candidate == base,
            Operator::Greater => candidate > base,
            Operator::GreaterEqual => candidate >= base,
            Operator::Less => candidate < base,
            Operator::LessEqual => candidate <= base,
            Operator::Caret => candidate >= base && *candidate < caret_upper_bound(base),
            Operator::Tilde => {
                let upper = Version::new(base.major, base.minor.saturating_add(1), 0);
                candidate >= base && *candidate < upper
            }
        }
    }
}

fn caret_upper_bound(base: &Version) -> Version {
    if base.major > 0 {
        Version::new(base.major.saturating_add(1), 0, 0)
    } else if base.minor > 0 {
        Version::new(0, base.minor.saturating_add(1), 0)
    } else {
        Version::new(0, 0, base.patch.saturating_add(1))
    }
}

/// A set of comparators that a version must all satisfy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VersionReq {
    comparators: Vec<Comparator>,
}

impl VersionReq {
    /// A requirement every version satisfies.
    pub fn any() -> Self {
        Self::default()
    }

    /// Returns true if every version satisfies this requirement.
    pub fn is_any(&self) -> bool {
        self.comparators.is_empty()
    }

    /// Returns true if the version satisfies every comparator.
    pub fn matches(&self, version: &Version) -> bool {
        self.comparators
            .iter()
            .all(|comparator| comparator.matches(version))
    }
}

impl FromStr for VersionReq {
    type Err = PkgError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.is_empty() || text == "*" {
            return Ok(Self::any());
        }
        let comparators = text
            .split(',')
            .map(Comparator::parse)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { comparators })
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.comparators.is_empty() {
            return f.write_str("*");
        }
        for (index, comparator) in self.comparators.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}{}", comparator.operator.symbol(), comparator.version)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        text.parse().expect("valid version")
    }

    fn req(text: &str) -> VersionReq {
        text.parse().expect("valid requirement")
    }

    #[test]
    fn parses_and_orders_versions() {
        assert_eq!(v("1.2.3"), Version::new(1, 2, 3));
        assert_eq!(v("1.2.3").to_string(), "1.2.3");
        assert!(v("1.10.0") > v("1.9.9"));
        assert!(v("2.0.0") > v("1.99.99"));
    }

    #[test]
    fn rejects_bad_versions() {
        for bad in [
            "1.2",
            "1.2.3.4",
            "1.x.3",
            "",
            "1..3",
            "+1.2.3",
            "-1.0.0",
            "1.2.3-beta",
        ] {
            assert!(
                bad.parse::<Version>().is_err(),
                "'{bad}' should be rejected"
            );
        }
        assert!("99999999999999999999.0.0".parse::<Version>().is_err());
    }

    #[test]
    fn exact_and_ordering_operators() {
        assert!(req("1.2.3").matches(&v("1.2.3")));
        assert!(!req("1.2.3").matches(&v("1.2.4")));
        assert!(req("=1.2.3").matches(&v("1.2.3")));
        assert!(req(">1.2.3").matches(&v("1.2.4")));
        assert!(!req(">1.2.3").matches(&v("1.2.3")));
        assert!(req(">=1.2.3").matches(&v("1.2.3")));
        assert!(req("<2.0.0").matches(&v("1.9.9")));
        assert!(!req("<2.0.0").matches(&v("2.0.0")));
        assert!(req("<=2.0.0").matches(&v("2.0.0")));
    }

    #[test]
    fn caret_and_tilde() {
        let caret = req("^1.2.3");
        assert!(caret.matches(&v("1.2.3")));
        assert!(caret.matches(&v("1.9.0")));
        assert!(!caret.matches(&v("2.0.0")));
        assert!(!caret.matches(&v("1.2.2")));

        let caret_zero = req("^0.2.3");
        assert!(caret_zero.matches(&v("0.2.9")));
        assert!(!caret_zero.matches(&v("0.3.0")));

        let caret_zero_zero = req("^0.0.3");
        assert!(caret_zero_zero.matches(&v("0.0.3")));
        assert!(!caret_zero_zero.matches(&v("0.0.4")));

        let tilde = req("~1.2.3");
        assert!(tilde.matches(&v("1.2.9")));
        assert!(!tilde.matches(&v("1.3.0")));
    }

    #[test]
    fn conjunctions_and_wildcards() {
        let range = req(">=1.0.0, <2.0.0");
        assert!(range.matches(&v("1.5.0")));
        assert!(!range.matches(&v("2.0.0")));
        assert!(!range.matches(&v("0.9.0")));

        assert!(req("*").is_any());
        assert!(req("").is_any());
        assert!(req("*").matches(&v("0.0.1")));
    }

    #[test]
    fn partial_versions_are_padded() {
        assert!(req(">=1.2").matches(&v("1.2.0")));
        assert!(req("^1").matches(&v("1.9.9")));
        assert!(!req("^1").matches(&v("2.0.0")));
    }

    #[test]
    fn rejects_bad_requirements() {
        for bad in [">=", "^x", "1.2.3,", ",1.0.0", ">>1.0.0", "1.2.3.4"] {
            assert!(
                bad.parse::<VersionReq>().is_err(),
                "'{bad}' should be rejected"
            );
        }
    }

    #[test]
    fn display_round_trips() {
        for text in [">=1.0.0, <2.0.0", "^0.2.3", "~1.2.3", "=1.0.0", "*"] {
            let parsed = req(text);
            assert_eq!(parsed.to_string(), text);
            assert_eq!(req(&parsed.to_string()), parsed);
        }
    }
}

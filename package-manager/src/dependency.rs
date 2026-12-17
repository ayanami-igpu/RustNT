//! Package names and dependency specifications.

use std::fmt;
use std::str::FromStr;

use crate::error::PkgError;
use crate::version::VersionReq;

/// Checks a package name: 1-64 characters of lowercase ASCII letters, digits,
/// `-` and `_`, not starting with `-`. The restriction keeps names safe to use
/// as file names and as configuration keys.
pub fn validate_package_name(name: &str) -> Result<(), PkgError> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '-' | '_'));
    if valid {
        Ok(())
    } else {
        Err(PkgError::InvalidName(name.to_string()))
    }
}

/// A requirement on another package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Name of the required package.
    pub name: String,
    /// Acceptable versions.
    pub requirement: VersionReq,
}

impl Dependency {
    /// Creates a dependency after validating the name.
    pub fn new(name: &str, requirement: VersionReq) -> Result<Self, PkgError> {
        validate_package_name(name)?;
        Ok(Self {
            name: name.to_string(),
            requirement,
        })
    }
}

impl FromStr for Dependency {
    type Err = PkgError;

    /// Parses `name` or `name <requirement>`, for example `libfoo >=1.0.0, <2.0.0`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let (name, rest) = match text.split_once(char::is_whitespace) {
            Some((name, rest)) => (name, rest.trim()),
            None => (text, ""),
        };
        if name.is_empty() {
            return Err(PkgError::InvalidDependency(text.to_string()));
        }
        let requirement = rest.parse()?;
        Self::new(name, requirement)
    }
}

impl fmt::Display for Dependency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.requirement.is_any() {
            f.write_str(&self.name)
        } else {
            write!(f, "{} {}", self.name, self.requirement)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version::Version;

    #[test]
    fn validates_names() {
        for good in ["a", "libfoo", "my-app_2", "x".repeat(64).as_str()] {
            assert!(
                validate_package_name(good).is_ok(),
                "'{good}' should be valid"
            );
        }
        for bad in [
            "",
            "-lead",
            "Upper",
            "has space",
            "dot.name",
            "../escape",
            "a/b",
            &"x".repeat(65),
        ] {
            assert!(
                validate_package_name(bad).is_err(),
                "'{bad}' should be invalid"
            );
        }
    }

    #[test]
    fn parses_dependencies() {
        let bare: Dependency = "libfoo".parse().expect("parses");
        assert!(bare.requirement.is_any());
        assert_eq!(bare.to_string(), "libfoo");

        let ranged: Dependency = "libfoo >=1.0.0, <2.0.0".parse().expect("parses");
        assert_eq!(ranged.name, "libfoo");
        assert!(ranged.requirement.matches(&Version::new(1, 5, 0)));
        assert!(!ranged.requirement.matches(&Version::new(2, 0, 0)));
        assert_eq!(ranged.to_string(), "libfoo >=1.0.0, <2.0.0");
        assert_eq!(
            ranged.to_string().parse::<Dependency>().expect("reparses"),
            ranged
        );
    }

    #[test]
    fn rejects_bad_dependencies() {
        assert!("".parse::<Dependency>().is_err());
        assert!("Bad >=1.0.0".parse::<Dependency>().is_err());
        assert!("libfoo >>1".parse::<Dependency>().is_err());
    }
}

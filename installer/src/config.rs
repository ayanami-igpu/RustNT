//! Validated system settings.

use crate::{err, InstallError};

/// Settings the installer asks the user for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemConfig {
    /// Machine name.
    pub hostname: String,
    /// First user's login name.
    pub username: String,
    /// Locale, for example `en_US.UTF-8`.
    pub locale: String,
    /// Time zone, for example `Asia/Jakarta`.
    pub timezone: String,
    /// Keyboard layout, for example `us`.
    pub keyboard: String,
}

/// Hostname per RFC 1123: labels of letters, digits and hyphens, not starting
/// or ending with a hyphen, each at most 63 characters, 253 in total.
pub fn validate_hostname(name: &str) -> Result<(), InstallError> {
    let label_ok = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if !name.is_empty() && name.len() <= 253 && name.split('.').all(label_ok) {
        Ok(())
    } else {
        err(format!("'{name}' is not a valid host name"))
    }
}

/// User name: 1-32 characters from `a-z 0-9 _ -`, starting with a letter or
/// underscore, and not a reserved system name.
pub fn validate_username(name: &str) -> Result<(), InstallError> {
    const RESERVED: [&str; 6] = ["root", "daemon", "bin", "sys", "nobody", "www-data"];
    let first_ok = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let valid = first_ok
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if !valid {
        return err(format!("'{name}' is not a valid user name"));
    }
    if RESERVED.contains(&name) {
        return err(format!("'{name}' is a reserved system name"));
    }
    Ok(())
}

/// Locale such as `en_US.UTF-8` or `id_ID.UTF-8`.
pub fn validate_locale(locale: &str) -> Result<(), InstallError> {
    let valid = locale.strip_suffix(".UTF-8").is_some_and(|base| {
        base.split_once('_').is_some_and(|(language, country)| {
            (2..=3).contains(&language.len())
                && language.bytes().all(|b| b.is_ascii_lowercase())
                && country.len() == 2
                && country.bytes().all(|b| b.is_ascii_uppercase())
        })
    });
    if valid {
        Ok(())
    } else {
        err(format!("'{locale}' is not a locale like en_US.UTF-8"))
    }
}

/// Time zone name such as `Asia/Jakarta` or `America/Argentina/Buenos_Aires`,
/// or `UTC`.
pub fn validate_timezone(zone: &str) -> Result<(), InstallError> {
    let part_ok = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'))
            && part.chars().next().is_some_and(|c| c.is_ascii_uppercase())
    };
    let valid = zone == "UTC"
        || (zone.contains('/') && zone.split('/').all(part_ok) && zone.split('/').count() <= 3);
    if valid {
        Ok(())
    } else {
        err(format!("'{zone}' is not a time zone like Asia/Jakarta"))
    }
}

/// Keyboard layout code: 2-8 lowercase letters or digits (for example `us`,
/// `de`, `dvorak`).
pub fn validate_keyboard(layout: &str) -> Result<(), InstallError> {
    if (2..=8).contains(&layout.len())
        && layout
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        Ok(())
    } else {
        err(format!("'{layout}' is not a keyboard layout code"))
    }
}

impl SystemConfig {
    /// Checks every field.
    pub fn validate(&self) -> Result<(), InstallError> {
        validate_hostname(&self.hostname)?;
        validate_username(&self.username)?;
        validate_locale(&self.locale)?;
        validate_timezone(&self.timezone)?;
        validate_keyboard(&self.keyboard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames() {
        for ok in ["ayanami", "rust-nt", "a", "host.example.org", "a1"] {
            assert!(validate_hostname(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "-a",
            "a-",
            "a b",
            "a..b",
            "a_b",
            ".a",
            &"x".repeat(64),
            "host;rm",
        ] {
            assert!(validate_hostname(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn usernames() {
        for ok in ["rei", "_svc", "user-1", "a_b"] {
            assert!(validate_username(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "Rei",
            "1user",
            "-a",
            "root",
            "nobody",
            "a b",
            &"x".repeat(33),
            "a:b",
        ] {
            assert!(validate_username(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn locales_zones_and_layouts() {
        for ok in ["en_US.UTF-8", "id_ID.UTF-8", "fil_PH.UTF-8"] {
            assert!(validate_locale(ok).is_ok(), "{ok}");
        }
        for bad in [
            "en_US",
            "EN_us.UTF-8",
            "en.UTF-8",
            "en_US.UTF-8; x",
            "e_US.UTF-8",
        ] {
            assert!(validate_locale(bad).is_err(), "{bad}");
        }
        for ok in [
            "Asia/Jakarta",
            "UTC",
            "America/Argentina/Buenos_Aires",
            "Etc/GMT+5",
        ] {
            assert!(validate_timezone(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "jakarta",
            "Asia/",
            "../etc",
            "Asia/Jak arta",
            "A/B/C/D",
            "asia/jakarta",
        ] {
            assert!(validate_timezone(bad).is_err(), "{bad}");
        }
        assert!(validate_keyboard("us").is_ok() && validate_keyboard("dvorak").is_ok());
        for bad in ["u", "US", "us layout", "toolonglayout"] {
            assert!(validate_keyboard(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn whole_config_validation() {
        let mut config = SystemConfig {
            hostname: "ayanami".into(),
            username: "rei".into(),
            locale: "en_US.UTF-8".into(),
            timezone: "Asia/Jakarta".into(),
            keyboard: "us".into(),
        };
        assert!(config.validate().is_ok());
        config.timezone = "nowhere".into();
        assert!(config.validate().is_err());
    }
}

//! User accounts and authentication.
//!
//! The store keeps one record per user with a salted PBKDF2 password hash.
//! Plain passwords are never stored or logged. This is the desktop's own
//! account list; integration with system accounts (PAM, `/etc/shadow`) is
//! planned separately.
//!
//! File format:
//!
//! ```toml
//! [user.alice]
//! display_name = "Alice"
//! password_hash = "pbkdf2-sha256$600000$<salt>$<hash>"
//! admin = true
//! ```

use std::collections::BTreeMap;
use std::fmt;

use rustnt_config::{self as config, Document, Value};

use crate::password::{PasswordError, PasswordHash, DEFAULT_ITERATIONS, SALT_LEN};

/// Shortest accepted password, in characters.
pub const MIN_PASSWORD_LEN: usize = 8;

/// Errors produced by account operations.
#[derive(Debug)]
pub enum AccountError {
    /// The user name is not acceptable.
    InvalidName(String),
    /// A user with this name exists.
    AlreadyExists(String),
    /// No user has this name.
    UnknownUser(String),
    /// The password is shorter than [`MIN_PASSWORD_LEN`] characters.
    WeakPassword,
    /// The user name or password is wrong. The message does not say which.
    InvalidCredentials,
    /// Removing or demoting this user would leave no administrator.
    LastAdmin(String),
    /// Hashing failed.
    Password(PasswordError),
    /// The accounts file is not valid configuration syntax.
    Config(config::ParseError),
    /// A field of the accounts file is invalid.
    InvalidField {
        /// User the field belongs to.
        user: String,
        /// Why it was rejected.
        reason: String,
    },
}

impl fmt::Display for AccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(name) => write!(
                f,
                "invalid user name '{name}': use 1-32 lowercase letters, digits, '-' or '_', \
                 starting with a letter or '_'"
            ),
            Self::AlreadyExists(name) => write!(f, "user '{name}' already exists"),
            Self::UnknownUser(name) => write!(f, "unknown user '{name}'"),
            Self::WeakPassword => {
                write!(
                    f,
                    "password must be at least {MIN_PASSWORD_LEN} characters long"
                )
            }
            Self::InvalidCredentials => write!(f, "incorrect user name or password"),
            Self::LastAdmin(name) => {
                write!(
                    f,
                    "'{name}' is the last administrator and cannot be removed or demoted"
                )
            }
            Self::Password(error) => write!(f, "{error}"),
            Self::Config(error) => write!(f, "{error}"),
            Self::InvalidField { user, reason } => write!(f, "user '{user}': {reason}"),
        }
    }
}

impl std::error::Error for AccountError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Password(error) => Some(error),
            Self::Config(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PasswordError> for AccountError {
    fn from(error: PasswordError) -> Self {
        Self::Password(error)
    }
}

impl From<config::ParseError> for AccountError {
    fn from(error: config::ParseError) -> Self {
        Self::Config(error)
    }
}

/// One user account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAccount {
    /// Login name.
    pub name: String,
    /// Name shown on the login and lock screens.
    pub display_name: String,
    /// Stored password hash.
    pub password_hash: String,
    /// Whether the user may change system settings and manage accounts.
    pub admin: bool,
}

/// A set of user accounts.
#[derive(Debug, Clone)]
pub struct AccountStore {
    users: BTreeMap<String, UserAccount>,
    iterations: u32,
}

impl Default for AccountStore {
    fn default() -> Self {
        Self::new()
    }
}

impl AccountStore {
    /// An empty store that hashes with [`DEFAULT_ITERATIONS`].
    pub fn new() -> Self {
        Self::with_iterations(DEFAULT_ITERATIONS)
    }

    /// An empty store with a custom iteration count (for tests and tuning).
    pub fn with_iterations(iterations: u32) -> Self {
        Self {
            users: BTreeMap::new(),
            iterations,
        }
    }

    /// Adds a user. `salt` must be random and unique; see
    /// [`crate::password::random_salt`].
    pub fn add_user(
        &mut self,
        name: &str,
        display_name: &str,
        password: &str,
        admin: bool,
        salt: &[u8],
    ) -> Result<(), AccountError> {
        validate_name(name)?;
        if self.users.contains_key(name) {
            return Err(AccountError::AlreadyExists(name.to_string()));
        }
        let password_hash = self.hash(password, salt)?;
        self.users.insert(
            name.to_string(),
            UserAccount {
                name: name.to_string(),
                display_name: if display_name.trim().is_empty() {
                    name.to_string()
                } else {
                    display_name.trim().to_string()
                },
                password_hash,
                admin,
            },
        );
        Ok(())
    }

    /// Replaces a user's password.
    pub fn set_password(
        &mut self,
        name: &str,
        password: &str,
        salt: &[u8],
    ) -> Result<(), AccountError> {
        let password_hash = self.hash(password, salt)?;
        self.users
            .get_mut(name)
            .ok_or_else(|| AccountError::UnknownUser(name.to_string()))?
            .password_hash = password_hash;
        Ok(())
    }

    /// Removes a user. The last administrator cannot be removed.
    pub fn remove_user(&mut self, name: &str) -> Result<UserAccount, AccountError> {
        let user = self
            .users
            .get(name)
            .ok_or_else(|| AccountError::UnknownUser(name.to_string()))?;
        if user.admin && self.users.values().filter(|other| other.admin).count() == 1 {
            return Err(AccountError::LastAdmin(name.to_string()));
        }
        self.users
            .remove(name)
            .ok_or_else(|| AccountError::UnknownUser(name.to_string()))
    }

    /// Looks up a user.
    pub fn get(&self, name: &str) -> Option<&UserAccount> {
        self.users.get(name)
    }

    /// All users in name order.
    pub fn users(&self) -> impl Iterator<Item = &UserAccount> {
        self.users.values()
    }

    /// Number of users.
    pub fn len(&self) -> usize {
        self.users.len()
    }

    /// Returns true if there are no users.
    pub fn is_empty(&self) -> bool {
        self.users.is_empty()
    }

    /// Checks a login. Unknown users cost the same time as wrong passwords,
    /// and both give the same error, so the result does not reveal which user
    /// names exist.
    pub fn authenticate(&self, name: &str, password: &str) -> Result<&UserAccount, AccountError> {
        let Some(user) = self.users.get(name) else {
            // Spend the hashing time anyway; the result is irrelevant.
            let _ = PasswordHash::create(password, &[0u8; SALT_LEN], self.iterations);
            return Err(AccountError::InvalidCredentials);
        };
        let hash = PasswordHash::parse(&user.password_hash)?;
        if hash.verify(password) {
            Ok(user)
        } else {
            Err(AccountError::InvalidCredentials)
        }
    }

    /// Parses an accounts file.
    pub fn parse(text: &str, iterations: u32) -> Result<Self, AccountError> {
        let document = config::parse(text)?;
        let mut store = Self::with_iterations(iterations);
        for (section, table) in document.sections() {
            if section.is_empty() {
                continue;
            }
            let name = section
                .strip_prefix("user.")
                .ok_or_else(|| AccountError::InvalidField {
                    user: section.to_string(),
                    reason: "sections must be named 'user.<name>'".to_string(),
                })?;
            validate_name(name)?;
            let field = |reason: &str| AccountError::InvalidField {
                user: name.to_string(),
                reason: reason.to_string(),
            };
            let password_hash = table
                .get("password_hash")
                .and_then(Value::as_str)
                .ok_or_else(|| field("missing 'password_hash'"))?;
            PasswordHash::parse(password_hash)?;
            let admin = match table.get("admin") {
                None => false,
                Some(value) => value
                    .as_bool()
                    .ok_or_else(|| field("'admin' must be true or false"))?,
            };
            let display_name = match table.get("display_name") {
                None => name.to_string(),
                Some(value) => value
                    .as_str()
                    .ok_or_else(|| field("'display_name' must be text"))?
                    .to_string(),
            };
            store.users.insert(
                name.to_string(),
                UserAccount {
                    name: name.to_string(),
                    display_name,
                    password_hash: password_hash.to_string(),
                    admin,
                },
            );
        }
        Ok(store)
    }

    /// Renders text that [`AccountStore::parse`] reads back identically.
    pub fn render(&self) -> String {
        let mut document = Document::new();
        for user in self.users.values() {
            let section = format!("user.{}", user.name);
            document.set(
                &section,
                "display_name",
                Value::String(user.display_name.clone()),
            );
            document.set(
                &section,
                "password_hash",
                Value::String(user.password_hash.clone()),
            );
            document.set(&section, "admin", Value::Bool(user.admin));
        }
        document.render()
    }

    fn hash(&self, password: &str, salt: &[u8]) -> Result<String, AccountError> {
        if password.chars().count() < MIN_PASSWORD_LEN {
            return Err(AccountError::WeakPassword);
        }
        Ok(PasswordHash::create(password, salt, self.iterations)?.encode())
    }
}

fn validate_name(name: &str) -> Result<(), AccountError> {
    let mut characters = name.chars();
    let valid_start = characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first == '_');
    let valid_rest = characters
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '-' | '_'));
    if valid_start && valid_rest && name.len() <= 32 {
        Ok(())
    } else {
        Err(AccountError::InvalidName(name.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: [u8; SALT_LEN] = [3u8; SALT_LEN];

    fn store() -> AccountStore {
        let mut store = AccountStore::with_iterations(200);
        store
            .add_user("alice", "Alice", "wonderland1", true, &SALT)
            .expect("add alice");
        store
            .add_user("bob", "", "builder-pass", false, &[4u8; SALT_LEN])
            .expect("add bob");
        store
    }

    #[test]
    fn adds_and_authenticates_users() {
        let store = store();
        assert_eq!(store.len(), 2);
        assert_eq!(
            store.get("bob").map(|u| u.display_name.as_str()),
            Some("bob")
        );
        let user = store.authenticate("alice", "wonderland1").expect("login");
        assert!(user.admin);
        assert!(!user.password_hash.contains("wonderland1"));
    }

    #[test]
    fn wrong_credentials_are_indistinguishable() {
        let store = store();
        let wrong_password = store
            .authenticate("alice", "nope-nope")
            .expect_err("rejected");
        let unknown_user = store
            .authenticate("mallory", "wonderland1")
            .expect_err("rejected");
        assert!(matches!(wrong_password, AccountError::InvalidCredentials));
        assert!(matches!(unknown_user, AccountError::InvalidCredentials));
        assert_eq!(wrong_password.to_string(), unknown_user.to_string());
    }

    #[test]
    fn validates_names_and_passwords() {
        let mut store = AccountStore::with_iterations(10);
        for bad in ["", "Alice", "1user", "has space", "a/b", &"x".repeat(33)] {
            assert!(
                matches!(
                    store.add_user(bad, "", "long-enough-pw", false, &SALT),
                    Err(AccountError::InvalidName(_))
                ),
                "'{bad}' should be rejected"
            );
        }
        assert!(matches!(
            store.add_user("alice", "", "short", false, &SALT),
            Err(AccountError::WeakPassword)
        ));
        assert!(matches!(
            store.add_user("alice", "", "long-enough-pw", false, &[1u8; 2]),
            Err(AccountError::Password(PasswordError::InvalidSalt))
        ));
        assert!(store.is_empty(), "failed adds leave no trace");
        store
            .add_user("_svc-1", "", "long-enough-pw", false, &SALT)
            .expect("valid name");
        assert!(matches!(
            store.add_user("_svc-1", "", "long-enough-pw", false, &SALT),
            Err(AccountError::AlreadyExists(_))
        ));
    }

    #[test]
    fn changes_passwords() {
        let mut store = store();
        store
            .set_password("bob", "a-brand-new-pass", &[8u8; SALT_LEN])
            .expect("change");
        assert!(store.authenticate("bob", "builder-pass").is_err());
        assert!(store.authenticate("bob", "a-brand-new-pass").is_ok());
        assert!(matches!(
            store.set_password("ghost", "a-brand-new-pass", &SALT),
            Err(AccountError::UnknownUser(_))
        ));
        assert!(matches!(
            store.set_password("bob", "tiny", &SALT),
            Err(AccountError::WeakPassword)
        ));
        assert!(
            store.authenticate("bob", "a-brand-new-pass").is_ok(),
            "a failed change keeps the old password"
        );
    }

    #[test]
    fn the_last_admin_cannot_be_removed() {
        let mut store = store();
        assert!(matches!(
            store.remove_user("alice"),
            Err(AccountError::LastAdmin(_))
        ));
        store.remove_user("bob").expect("remove non-admin");
        assert!(matches!(
            store.remove_user("bob"),
            Err(AccountError::UnknownUser(_))
        ));
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn render_round_trips_and_still_authenticates() {
        let store = store();
        let text = store.render();
        assert!(!text.contains("wonderland1"));
        let reloaded = AccountStore::parse(&text, 200).expect("reparses");
        assert_eq!(reloaded.len(), 2);
        assert!(reloaded.authenticate("alice", "wonderland1").is_ok());
        assert_eq!(reloaded.render(), text);
    }

    #[test]
    fn rejects_bad_account_files() {
        let hash = PasswordHash::create("whatever-pw", &SALT, 10)
            .expect("hash")
            .encode();
        let good = format!("[user.carol]\npassword_hash = \"{hash}\"\n");
        let carol = AccountStore::parse(&good, 10).expect("parses");
        assert_eq!(carol.get("carol").map(|u| u.admin), Some(false));

        for bad in [
            "[carol]\npassword_hash = \"x\"\n".to_string(),
            "[user.Carol]\npassword_hash = \"x\"\n".to_string(),
            "[user.carol]\ndisplay_name = \"C\"\n".to_string(),
            "[user.carol]\npassword_hash = \"plaintext\"\n".to_string(),
            format!("[user.carol]\npassword_hash = \"{hash}\"\nadmin = \"yes\"\n"),
            "garbage".to_string(),
        ] {
            assert!(
                AccountStore::parse(&bad, 10).is_err(),
                "'{bad}' should be rejected"
            );
        }
    }
}

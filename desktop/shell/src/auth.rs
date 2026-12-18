//! Login manager and lock screen with brute-force throttling.
//!
//! Time is supplied by the caller (seconds since the Unix epoch), which keeps
//! the logic deterministic and testable.

use std::collections::BTreeMap;

use rustnt_security::{AccountError, AccountStore};

/// Failed attempts allowed before throttling starts.
pub const FREE_ATTEMPTS: u32 = 3;
/// Longest delay between attempts, in seconds.
pub const MAX_DELAY_SECS: u64 = 300;

/// Why a login or unlock attempt failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    /// Too many failures; try again later. The password was not checked.
    Throttled {
        /// Seconds until the next attempt is allowed.
        retry_after_secs: u64,
    },
    /// The credentials are wrong.
    Incorrect,
    /// The account store failed in another way (for example a corrupt hash).
    Account(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Throttled { retry_after_secs } => {
                write!(
                    f,
                    "too many failed attempts; try again in {retry_after_secs} seconds"
                )
            }
            Self::Incorrect => f.write_str("incorrect user name or password"),
            Self::Account(message) => write!(f, "account error: {message}"),
        }
    }
}

impl std::error::Error for AuthError {}

/// Tracks failed attempts and enforces an increasing delay.
#[derive(Debug, Clone, Default)]
pub struct Throttle {
    failures: u32,
    last_failure: u64,
}

impl Throttle {
    /// Delay required after the current number of failures.
    pub fn delay_secs(&self) -> u64 {
        if self.failures < FREE_ATTEMPTS {
            return 0;
        }
        let exponent = (self.failures - FREE_ATTEMPTS).min(6);
        (5u64 << exponent).min(MAX_DELAY_SECS)
    }

    /// Seconds still to wait at `now`, or zero if an attempt is allowed.
    pub fn remaining(&self, now: u64) -> u64 {
        let ready_at = self.last_failure.saturating_add(self.delay_secs());
        ready_at.saturating_sub(now)
    }

    /// Records a failed attempt.
    pub fn record_failure(&mut self, now: u64) {
        self.failures = self.failures.saturating_add(1);
        self.last_failure = now;
    }

    /// Clears the history after a success.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Number of consecutive failures.
    pub fn failures(&self) -> u32 {
        self.failures
    }
}

fn check(
    throttle: &mut Throttle,
    now: u64,
    name: &str,
    password: &str,
    accounts: &AccountStore,
) -> Result<(), AuthError> {
    let remaining = throttle.remaining(now);
    if remaining > 0 {
        return Err(AuthError::Throttled {
            retry_after_secs: remaining,
        });
    }
    match accounts.authenticate(name, password) {
        Ok(_) => {
            throttle.reset();
            Ok(())
        }
        Err(AccountError::InvalidCredentials) => {
            throttle.record_failure(now);
            Err(AuthError::Incorrect)
        }
        Err(other) => Err(AuthError::Account(other.to_string())),
    }
}

/// The lock screen of one logged-in user.
#[derive(Debug, Clone)]
pub struct LockScreen {
    username: String,
    locked: bool,
    throttle: Throttle,
}

impl LockScreen {
    /// Creates an unlocked lock screen for `username`.
    pub fn new(username: &str) -> Self {
        Self {
            username: username.to_string(),
            locked: false,
            throttle: Throttle::default(),
        }
    }

    /// Locks the session.
    pub fn lock(&mut self) {
        self.locked = true;
    }

    /// Whether the session is locked.
    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// The user the screen belongs to.
    pub fn username(&self) -> &str {
        &self.username
    }

    /// Tries to unlock. A throttled attempt is rejected without checking the
    /// password, even when the password is right.
    pub fn try_unlock(
        &mut self,
        now: u64,
        password: &str,
        accounts: &AccountStore,
    ) -> Result<(), AuthError> {
        if !self.locked {
            return Ok(());
        }
        check(&mut self.throttle, now, &self.username, password, accounts)?;
        self.locked = false;
        Ok(())
    }
}

/// The login manager: owns the accounts and the per-user throttles.
#[derive(Debug)]
pub struct LoginManager {
    accounts: AccountStore,
    throttles: BTreeMap<String, Throttle>,
    current_user: Option<String>,
}

impl LoginManager {
    /// Creates a login manager over `accounts`.
    pub fn new(accounts: AccountStore) -> Self {
        Self {
            accounts,
            throttles: BTreeMap::new(),
            current_user: None,
        }
    }

    /// The account store.
    pub fn accounts(&self) -> &AccountStore {
        &self.accounts
    }

    /// The account store, for administration.
    pub fn accounts_mut(&mut self) -> &mut AccountStore {
        &mut self.accounts
    }

    /// Names shown on the login screen.
    pub fn users(&self) -> Vec<&str> {
        self.accounts
            .users()
            .map(|user| user.name.as_str())
            .collect()
    }

    /// The logged-in user, if any.
    pub fn current_user(&self) -> Option<&str> {
        self.current_user.as_deref()
    }

    /// Logs a user in. Throttling is tracked only for existing users, so
    /// random guesses cannot grow the table without bound.
    pub fn login(&mut self, now: u64, name: &str, password: &str) -> Result<(), AuthError> {
        if self.accounts.get(name).is_none() {
            // Same cost and same answer as a wrong password.
            let _ = self.accounts.authenticate(name, password);
            return Err(AuthError::Incorrect);
        }
        let throttle = self.throttles.entry(name.to_string()).or_default();
        check(throttle, now, name, password, &self.accounts)?;
        self.current_user = Some(name.to_string());
        Ok(())
    }

    /// Logs the current user out.
    pub fn logout(&mut self) {
        self.current_user = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounts() -> AccountStore {
        let mut store = AccountStore::with_iterations(200);
        store
            .add_user("rei", "Rei", "correct horse", true, b"salt-for-rei-0001")
            .expect("add rei");
        store
            .add_user(
                "asuka",
                "Asuka",
                "battery staple",
                false,
                b"salt-for-asuka-01",
            )
            .expect("add asuka");
        store
    }

    #[test]
    fn throttle_delays_grow_and_cap() {
        let mut throttle = Throttle::default();
        for _ in 0..FREE_ATTEMPTS {
            assert_eq!(throttle.delay_secs(), 0);
            throttle.record_failure(100);
        }
        assert_eq!(throttle.delay_secs(), 5);
        throttle.record_failure(100);
        assert_eq!(throttle.delay_secs(), 10);
        for _ in 0..20 {
            throttle.record_failure(100);
        }
        assert_eq!(throttle.delay_secs(), MAX_DELAY_SECS);
        assert_eq!(throttle.remaining(100), MAX_DELAY_SECS);
        assert_eq!(throttle.remaining(100 + MAX_DELAY_SECS), 0);
        throttle.reset();
        assert_eq!(throttle.failures(), 0);
    }

    #[test]
    fn login_succeeds_and_logs_out() {
        let mut manager = LoginManager::new(accounts());
        assert_eq!(manager.users(), vec!["asuka", "rei"]);
        manager.login(10, "rei", "correct horse").expect("login");
        assert_eq!(manager.current_user(), Some("rei"));
        manager.logout();
        assert_eq!(manager.current_user(), None);
    }

    #[test]
    fn wrong_password_and_unknown_user_look_the_same() {
        let mut manager = LoginManager::new(accounts());
        assert_eq!(
            manager.login(10, "rei", "nope nope"),
            Err(AuthError::Incorrect)
        );
        assert_eq!(
            manager.login(10, "ghost", "nope nope"),
            Err(AuthError::Incorrect)
        );
        assert!(!manager.throttles.contains_key("ghost"));
        assert_eq!(manager.current_user(), None);
    }

    #[test]
    fn repeated_failures_block_even_the_right_password() {
        let mut manager = LoginManager::new(accounts());
        for _ in 0..FREE_ATTEMPTS {
            assert_eq!(
                manager.login(100, "rei", "wrong wrong"),
                Err(AuthError::Incorrect)
            );
        }
        assert_eq!(
            manager.login(101, "rei", "correct horse"),
            Err(AuthError::Throttled {
                retry_after_secs: 4
            })
        );
        assert_eq!(manager.current_user(), None);
        // Another user is not affected.
        manager
            .login(101, "asuka", "battery staple")
            .expect("asuka");
        manager.logout();
        // After the delay the right password works and clears the history.
        manager
            .login(105, "rei", "correct horse")
            .expect("rei after delay");
        manager.logout();
        assert_eq!(
            manager.login(105, "rei", "wrong wrong"),
            Err(AuthError::Incorrect)
        );
    }

    #[test]
    fn lock_screen_unlocks_with_the_right_password() {
        let accounts = accounts();
        let mut screen = LockScreen::new("rei");
        assert!(!screen.is_locked());
        screen
            .try_unlock(1, "anything", &accounts)
            .expect("not locked");
        screen.lock();
        assert!(screen.is_locked());
        assert_eq!(
            screen.try_unlock(2, "wrong wrong", &accounts),
            Err(AuthError::Incorrect)
        );
        assert!(screen.is_locked());
        screen
            .try_unlock(3, "correct horse", &accounts)
            .expect("unlock");
        assert!(!screen.is_locked());
        assert_eq!(screen.username(), "rei");
    }

    #[test]
    fn lock_screen_throttles() {
        let accounts = accounts();
        let mut screen = LockScreen::new("rei");
        screen.lock();
        for _ in 0..FREE_ATTEMPTS {
            let _ = screen.try_unlock(50, "wrong wrong", &accounts);
        }
        assert!(matches!(
            screen.try_unlock(51, "correct horse", &accounts),
            Err(AuthError::Throttled { .. })
        ));
        assert!(screen.is_locked());
        screen
            .try_unlock(60, "correct horse", &accounts)
            .expect("unlock later");
    }
}

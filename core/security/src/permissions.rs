//! Application capabilities and permission sets.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use crate::error::SecurityError;

/// Something an application must be explicitly allowed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Network access.
    Network,
    /// Show notifications.
    Notifications,
    /// Read and write the clipboard.
    Clipboard,
    /// Keep running without a visible window.
    BackgroundExecution,
    /// Use cameras.
    Camera,
    /// Use microphones.
    Microphone,
    /// Read the device location.
    Location,
    /// Use Bluetooth.
    Bluetooth,
    /// Access USB devices.
    Usb,
    /// Read and write removable and external storage.
    ExternalStorage,
    /// Read and write the user's home directory.
    HomeFiles,
    /// Change system settings.
    SystemSettings,
}

impl Capability {
    /// Every capability, in declaration order.
    pub const ALL: [Capability; 12] = [
        Capability::Network,
        Capability::Notifications,
        Capability::Clipboard,
        Capability::BackgroundExecution,
        Capability::Camera,
        Capability::Microphone,
        Capability::Location,
        Capability::Bluetooth,
        Capability::Usb,
        Capability::ExternalStorage,
        Capability::HomeFiles,
        Capability::SystemSettings,
    ];

    /// The stable name used in manifests.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Network => "network",
            Self::Notifications => "notifications",
            Self::Clipboard => "clipboard",
            Self::BackgroundExecution => "background-execution",
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Location => "location",
            Self::Bluetooth => "bluetooth",
            Self::Usb => "usb",
            Self::ExternalStorage => "external-storage",
            Self::HomeFiles => "home-files",
            Self::SystemSettings => "system-settings",
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Capability {
    type Err = SecurityError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|capability| capability.as_str() == text)
            .ok_or_else(|| SecurityError::UnknownCapability(text.to_string()))
    }
}

/// An ordered set of capabilities.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionSet {
    capabilities: BTreeSet<Capability>,
}

impl PermissionSet {
    /// Creates an empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses capability names such as `["network", "clipboard"]`.
    pub fn parse_list<I, S>(names: I) -> Result<Self, SecurityError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut set = Self::new();
        for name in names {
            set.grant(name.as_ref().parse()?);
        }
        Ok(set)
    }

    /// Adds a capability; returns true if it was not present.
    pub fn grant(&mut self, capability: Capability) -> bool {
        self.capabilities.insert(capability)
    }

    /// Removes a capability; returns true if it was present.
    pub fn revoke(&mut self, capability: Capability) -> bool {
        self.capabilities.remove(&capability)
    }

    /// Returns true if the capability is in the set.
    pub fn contains(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// Returns true if every capability here is also in `other`.
    pub fn is_subset_of(&self, other: &Self) -> bool {
        self.capabilities.is_subset(&other.capabilities)
    }

    /// Capabilities present in both sets.
    pub fn intersection(&self, other: &Self) -> Self {
        Self {
            capabilities: self
                .capabilities
                .intersection(&other.capabilities)
                .copied()
                .collect(),
        }
    }

    /// Iterates in a stable order.
    pub fn iter(&self) -> impl Iterator<Item = Capability> + '_ {
        self.capabilities.iter().copied()
    }

    /// Number of capabilities.
    pub fn len(&self) -> usize {
        self.capabilities.len()
    }

    /// Returns true if the set is empty.
    pub fn is_empty(&self) -> bool {
        self.capabilities.is_empty()
    }

    /// Manifest names of the capabilities, in stable order.
    pub fn names(&self) -> Vec<&'static str> {
        self.iter().map(Capability::as_str).collect()
    }
}

/// What an application asked for and what the user allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPermissions {
    requested: PermissionSet,
    granted: PermissionSet,
}

impl AppPermissions {
    /// Starts with nothing granted.
    pub fn new(requested: PermissionSet) -> Self {
        Self {
            requested,
            granted: PermissionSet::new(),
        }
    }

    /// Capabilities the application declared.
    pub fn requested(&self) -> &PermissionSet {
        &self.requested
    }

    /// Capabilities the user has granted.
    pub fn granted(&self) -> &PermissionSet {
        &self.granted
    }

    /// Grants a capability; fails if the application never requested it.
    pub fn grant(&mut self, capability: Capability) -> Result<(), SecurityError> {
        if !self.requested.contains(capability) {
            return Err(SecurityError::NotRequested(capability));
        }
        self.granted.grant(capability);
        Ok(())
    }

    /// Revokes a capability.
    pub fn revoke(&mut self, capability: Capability) {
        self.granted.revoke(capability);
    }

    /// Succeeds only if the capability was requested and granted.
    pub fn check(&self, capability: Capability) -> Result<(), SecurityError> {
        if self.requested.contains(capability) && self.granted.contains(capability) {
            Ok(())
        } else {
            Err(SecurityError::PermissionDenied(capability))
        }
    }

    /// The set that sandboxing should honor: granted and requested.
    pub fn effective(&self) -> PermissionSet {
        self.granted.intersection(&self.requested)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_names_round_trip() {
        for capability in Capability::ALL {
            assert_eq!(
                capability.as_str().parse::<Capability>().expect("parses"),
                capability
            );
        }
        assert!(matches!(
            "teleport".parse::<Capability>(),
            Err(SecurityError::UnknownCapability(_))
        ));
    }

    #[test]
    fn set_operations() {
        let mut a = PermissionSet::parse_list(["network", "camera"]).expect("parses");
        let b = PermissionSet::parse_list(["camera", "usb"]).expect("parses");
        assert_eq!(a.len(), 2);
        assert!(a.contains(Capability::Network));
        assert_eq!(a.intersection(&b).names(), vec!["camera"]);
        assert!(!a.is_subset_of(&b));
        assert!(a.revoke(Capability::Network));
        assert!(!a.revoke(Capability::Network));
        assert!(a.is_subset_of(&b));
        assert!(PermissionSet::parse_list(["nope"]).is_err());
        assert!(PermissionSet::new().is_empty());
    }

    #[test]
    fn grants_require_a_request() {
        let requested = PermissionSet::parse_list(["network"]).expect("parses");
        let mut permissions = AppPermissions::new(requested);

        assert!(matches!(
            permissions.check(Capability::Network),
            Err(SecurityError::PermissionDenied(Capability::Network))
        ));
        permissions.grant(Capability::Network).expect("requested");
        assert!(permissions.check(Capability::Network).is_ok());
        assert!(matches!(
            permissions.grant(Capability::Camera),
            Err(SecurityError::NotRequested(Capability::Camera))
        ));
        assert_eq!(permissions.effective().names(), vec!["network"]);

        permissions.revoke(Capability::Network);
        assert!(permissions.check(Capability::Network).is_err());
    }
}

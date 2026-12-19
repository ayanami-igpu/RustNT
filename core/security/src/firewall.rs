//! Firewall policy and nftables ruleset generation.
//!
//! The policy is default-deny for incoming and forwarded traffic. The
//! generated ruleset is text; applying it (`nft -f`) is the caller's job and
//! needs root.
//!
//! ```toml
//! [firewall]
//! allow_tcp = [22, 443]
//! allow_udp = [5353]
//! icmp = true
//! outbound = "allow"          # or "deny"
//!
//! [firewall.ssh]
//! protocol = "tcp"
//! port = 2222
//! source = "192.168.1.0/24"
//! ```

use std::fmt;

/// Transport protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// TCP.
    Tcp,
    /// UDP.
    Udp,
}

impl Protocol {
    fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }
}

/// One allowed incoming service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Protocol.
    pub protocol: Protocol,
    /// Destination port, 1-65535.
    pub port: u16,
    /// Only accept from this IPv4 network (`a.b.c.d/n`), if set.
    pub source: Option<String>,
}

/// The whole policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    /// Allowed incoming services.
    pub rules: Vec<Rule>,
    /// Answer pings (rate limited).
    pub allow_icmp: bool,
    /// Allow outgoing traffic; if false, only loopback and replies pass.
    pub allow_outbound: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            allow_icmp: true,
            allow_outbound: true,
        }
    }
}

/// A policy error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyError(pub String);

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid firewall policy: {}", self.0)
    }
}

impl std::error::Error for PolicyError {}

/// Checks an IPv4 network in CIDR notation.
pub fn validate_cidr(text: &str) -> bool {
    let Some((address, prefix)) = text.split_once('/') else {
        return false;
    };
    let octets: Vec<&str> = address.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|o| {
            !o.is_empty()
                && o.len() <= 3
                && o.bytes().all(|b| b.is_ascii_digit())
                && o.parse::<u16>().is_ok_and(|n| n <= 255)
        })
        && !prefix.is_empty()
        && prefix.len() <= 2
        && prefix.bytes().all(|b| b.is_ascii_digit())
        && prefix.parse::<u8>().is_ok_and(|n| n <= 32)
}

impl Policy {
    /// Reads the `[firewall]` section and its `[firewall.<name>]` rules.
    pub fn parse(text: &str) -> Result<Self, PolicyError> {
        let document = rustnt_config::parse(text).map_err(|e| PolicyError(e.to_string()))?;
        let mut policy = Policy::default();
        let ports = |key: &str| -> Result<Vec<u16>, PolicyError> {
            let Some(values) = document.get("firewall", key).and_then(|v| v.as_array()) else {
                return Ok(Vec::new());
            };
            values
                .iter()
                .map(|value| {
                    value
                        .as_integer()
                        .and_then(|n| u16::try_from(n).ok())
                        .filter(|&n| n != 0)
                        .ok_or_else(|| PolicyError(format!("'{key}' must contain ports 1-65535")))
                })
                .collect()
        };
        for port in ports("allow_tcp")? {
            policy.rules.push(Rule {
                protocol: Protocol::Tcp,
                port,
                source: None,
            });
        }
        for port in ports("allow_udp")? {
            policy.rules.push(Rule {
                protocol: Protocol::Udp,
                port,
                source: None,
            });
        }
        if let Some(icmp) = document.get_bool("firewall", "icmp") {
            policy.allow_icmp = icmp;
        }
        match document.get_str("firewall", "outbound") {
            None | Some("allow") => {}
            Some("deny") => policy.allow_outbound = false,
            Some(other) => {
                return Err(PolicyError(format!(
                    "outbound must be 'allow' or 'deny', not '{other}'"
                )))
            }
        }
        for (section, _) in document.sections() {
            let Some(name) = section.strip_prefix("firewall.") else {
                continue;
            };
            let protocol = match document.get_str(section, "protocol") {
                Some("tcp") => Protocol::Tcp,
                Some("udp") => Protocol::Udp,
                _ => {
                    return Err(PolicyError(format!(
                        "[{section}] needs protocol = \"tcp\" or \"udp\""
                    )))
                }
            };
            let port = document
                .get_integer(section, "port")
                .and_then(|n| u16::try_from(n).ok())
                .filter(|&n| n != 0)
                .ok_or_else(|| PolicyError(format!("[{name}] needs a port from 1 to 65535")))?;
            let source = document.get_str(section, "source").map(str::to_string);
            policy.rules.push(Rule {
                protocol,
                port,
                source,
            });
        }
        policy.validate()?;
        Ok(policy)
    }

    /// Checks every rule.
    pub fn validate(&self) -> Result<(), PolicyError> {
        for rule in &self.rules {
            if rule.port == 0 {
                return Err(PolicyError("port 0 is not valid".to_string()));
            }
            if let Some(source) = &rule.source {
                if !validate_cidr(source) {
                    return Err(PolicyError(format!(
                        "'{source}' is not an IPv4 network like 192.168.1.0/24"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Renders an nftables script. Fails if the policy is invalid, so unsafe
    /// text can never reach the ruleset.
    pub fn render_nftables(&self) -> Result<String, PolicyError> {
        self.validate()?;
        let mut out = String::from(
            "#!/usr/sbin/nft -f\nflush ruleset\n\ntable inet rustnt {\n  chain input {\n    type filter hook input priority 0; policy drop;\n    ct state established,related accept\n    ct state invalid drop\n    iif \"lo\" accept\n",
        );
        if self.allow_icmp {
            out.push_str("    icmp type echo-request limit rate 5/second accept\n");
            out.push_str("    meta l4proto ipv6-icmp accept\n");
        }
        for rule in &self.rules {
            match &rule.source {
                Some(source) => out.push_str(&format!(
                    "    ip saddr {source} {} dport {} accept\n",
                    rule.protocol.as_str(),
                    rule.port
                )),
                None => out.push_str(&format!(
                    "    {} dport {} accept\n",
                    rule.protocol.as_str(),
                    rule.port
                )),
            }
        }
        out.push_str("  }\n\n  chain forward {\n    type filter hook forward priority 0; policy drop;\n  }\n\n");
        out.push_str("  chain output {\n    type filter hook output priority 0; ");
        if self.allow_outbound {
            out.push_str("policy accept;\n  }\n}\n");
        } else {
            out.push_str("policy drop;\n    ct state established,related accept\n    oif \"lo\" accept\n  }\n}\n");
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_denies_incoming() {
        let text = Policy::default().render_nftables().expect("render");
        assert!(text.contains("hook input priority 0; policy drop;"));
        assert!(text.contains("hook forward priority 0; policy drop;"));
        assert!(text.contains("ct state established,related accept"));
        assert!(text.contains("hook output priority 0; policy accept;"));
        assert!(!text.contains("dport"));
    }

    #[test]
    fn parses_ports_sources_and_outbound() {
        let policy = Policy::parse(
            "[firewall]\nallow_tcp = [22, 443]\nallow_udp = [5353]\nicmp = false\noutbound = \"deny\"\n\n[firewall.admin]\nprotocol = \"tcp\"\nport = 2222\nsource = \"192.168.1.0/24\"\n",
        )
        .expect("parse");
        assert_eq!(policy.rules.len(), 4);
        assert!(!policy.allow_icmp && !policy.allow_outbound);
        let text = policy.render_nftables().expect("render");
        assert!(text.contains("    tcp dport 22 accept\n"));
        assert!(text.contains("    udp dport 5353 accept\n"));
        assert!(text.contains("    ip saddr 192.168.1.0/24 tcp dport 2222 accept\n"));
        assert!(!text.contains("echo-request"));
        assert!(text.contains(
            "policy drop;\n    ct state established,related accept\n    oif \"lo\" accept"
        ));
    }

    #[test]
    fn rejects_invalid_policies() {
        for bad in [
            "[firewall]\nallow_tcp = [0]\n",
            "[firewall]\nallow_tcp = [70000]\n",
            "[firewall]\nallow_tcp = [\"ssh\"]\n",
            "[firewall]\noutbound = \"maybe\"\n",
            "[firewall.x]\nprotocol = \"icmp\"\nport = 1\n",
            "[firewall.x]\nprotocol = \"tcp\"\n",
            "[firewall.x]\nprotocol = \"tcp\"\nport = 22\nsource = \"1.2.3.4; drop\"\n",
            "[firewall.x]\nprotocol = \"tcp\"\nport = 22\nsource = \"300.1.1.1/8\"\n",
        ] {
            assert!(Policy::parse(bad).is_err(), "{bad}");
        }
        let injected = Policy {
            rules: vec![Rule {
                protocol: Protocol::Tcp,
                port: 22,
                source: Some("x\n accept".into()),
            }],
            ..Policy::default()
        };
        assert!(injected.render_nftables().is_err());
    }

    #[test]
    fn cidr_validation() {
        for ok in ["10.0.0.0/8", "192.168.1.0/24", "1.2.3.4/32", "0.0.0.0/0"] {
            assert!(validate_cidr(ok), "{ok}");
        }
        for bad in [
            "10.0.0.0",
            "10.0.0/8",
            "10.0.0.0/33",
            "10.0.0.256/8",
            "a.b.c.d/8",
            "10.0.0.0/",
            "/8",
            "1.2.3.4/ 8",
        ] {
            assert!(!validate_cidr(bad), "{bad}");
        }
    }
}

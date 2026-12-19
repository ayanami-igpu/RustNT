# Security (Phase 6)

All of this lives in `core/security` (`rustnt-security`), std-only.

| Module | What it does |
|---|---|
| `sha256`, `sha512` | Hashes (FIPS 180-4 test vectors) |
| `ed25519` | Ed25519 **verification** (RFC 8032 vectors 1 and 2 pass; canonical-S and canonical-point checks) |
| `keyring` | Trusted keys with revocation; `<key id>:<hex signature>` detached signatures |
| `password`, `accounts` | PBKDF2-HMAC-SHA256 passwords, account store, last admin protected |
| `permissions`, `sandbox` | Per-app capabilities and bubblewrap profiles |
| `firewall` | Default-deny policy rendered as an nftables script, with validated ports and IPv4 sources |
| `crash` | Panic hook that writes local crash reports, with pruning; nothing is sent anywhere |

## Honest limits

- The Ed25519 code is a from-scratch, variable-time **verifier**. It handles
  public data only and has not been independently audited. Signing is
  deliberately absent: maintainers sign offline with audited tools.
- The firewall module generates a ruleset; applying it needs root and `nft`.
- Sandbox enforcement still means "build the bubblewrap command from the
  profile"; running it needs `bwrap` and is not exercised in tests.
- Wiring signature checks into the package manager's install path is not done
  yet: the repository index is still verified by SHA-256 checksums only.

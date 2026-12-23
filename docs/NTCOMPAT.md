# NT compatibility core (`rustnt-nt`)

AyanamiOS runs Windows programs through a staged compatibility strategy.
The `rustnt-nt` crate is the technical heart of that strategy: it
understands PE images, NT status codes, the object manager, the process
model and the registry, and it decides, per program, whether the built-in
Rust environment can serve it or whether the Wine backend has to take
over.

## Design split: 50% ported, 50% original

The crate deliberately mixes two kinds of code:

**Ported concepts (~50%)** follow the algorithms and encodings of the
Windows NT 4.0 kernel sources, re-implemented as safe, idiomatic Rust.
Nothing is copied verbatim: every algorithm is re-expressed with Rust
types, checked arithmetic and `Result`-based error handling.

| Module | What was ported |
|---|---|
| `status` | NTSTATUS encoding (severity bits 30-31, customer bit 29, facility bits 16-28) and the constant values from `ntstatus.h` |
| `ntstring` | counted Unicode strings with a maximum length, and the 16-character uppercase name hash the object manager uses |
| `pe` | the loader validation order (MZ, PE signature, known machine, optional header magic, alignment pairs), section/import/relocation table parsing and the header checksum algorithm |
| `loader` | image mapping (sections at their RVAs, zero-filled tails, ordered and non-overlapping) and the base-relocation walk (`HIGHLOW`, `DIR64`) |
| `ob` | handle encoding (30-bit index in bits 2-31, 2 tag bits in bits 0-1), free-list handle allocation, `PointerCount`/`HandleCount` reference counting and 37-bucket directory hashing |
| `ps` | the ordered process creation sequence from `PspCreateProcess`: validate, resolve parent, allocate id, address space, object, publish, hand out a handle |
| `reg` | the hive cell model: bins with the `hbin` signature, cells with signed sizes (positive allocated, negative free), a free-cell chain, and `CmpGetValueKey`-style value queries that demand a large enough buffer |

**Original methods (~50%)** are AyanamiOS inventions that do not exist in
NT 4.0:

| Module | What is new |
|---|---|
| `paths` | NT path parsing and translation to Linux paths through a mount table (`\??\C:\...` and `\Device\HarddiskVolume1\...` to `drive_c/...`) |
| `syscall` | a typed service table: services declare their argument signature, pointer arguments are probed (length-checked) before a handler runs, and dispatch happens through an enum instead of a naked service table |
| `reg` (overlay) | a transactional overlay on top of a read-only base hive; writes land in an in-memory delta and can be committed atomically, which is how per-prefix registry deltas stay isolated |
| `exec` | the hybrid execution planner: analyse the PE, audit the sandbox, choose a backend (native loader vs Wine), and emit one sandbox-wrapped command line that both backends share |
| `ob` (Rust slots) | objects live in typed slots instead of raw pointers, so the same algorithms run without `unsafe` |

## The hybrid execution strategy

Windows support is staged:

1. **Today (Wine backend).** The planner analyses the image, translates
   its NT path to a Linux path through the mount table, wraps the launch
   in the sandbox audit from `rustnt-security` and runs the program
   through Wine in a managed prefix. The ported loader gives accurate
   diagnostics (machine, subsystem, imports, checksum) before Wine sees
   the file.
2. **Next (native loader path).** When a program imports only libraries
   the built-in environment provides (starting with an `ntdll`-compatible
   core) and its checksum verifies, the planner picks the native loader:
   the ported mapping and relocation code produce the in-memory image and
   the typed syscall table serves its system calls. Programs that need
   more of Win32 keep going through Wine.

The CLI exposes both halves:

```sh
rustnt nt info program.exe     # machine, subsystem, imports, checksum
rustnt nt plan program.exe ... # backend choice + sandboxed launch line
```

## Sandbox integration

Every plan starts with a security audit (`SandboxProfile::
audit_for_nt_process`): the file-system root must never be writable,
writable binds must stay below the allowed data root, and no bind may
expose credential stores. A profile that fails the audit blocks the
launch before a backend is chosen. The network stays disabled unless the
user granted the capability.

## Why NT 4.0 as the reference

NT 4.0's kernel sources describe a complete, self-consistent
microkernel-adjacent design: object manager, handle tables, registry
hives, PE image loading. Porting the *algorithms* (never the text) gives
AyanamiOS a precise semantic baseline for what a Windows program expects,
while the Rust re-implementation keeps the workspace free of `unsafe`
code, third-party dependencies and legacy pointer tricks.

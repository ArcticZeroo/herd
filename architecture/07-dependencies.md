# Crate Dependencies

## Workspace Cargo.toml

```toml
[workspace]
resolver = "2"
members = [
    "crates/herd-proto",
    "crates/herd-core",
    "crates/herd-daemon",
    "crates/herd-tui",
]

[workspace.package]
version = "0.1.0"
edition = "2024"
license = "MIT"

[workspace.dependencies]
# Async runtime
tokio = { version = "1", features = ["full"] }
tokio-util = { version = "0.7", features = ["codec"] }
tokio-stream = "0.1"

# gRPC
tonic = "0.12"
tonic-build = "0.12"
prost = "0.13"
prost-types = "0.13"

# Database
rusqlite = { version = "0.32", features = ["bundled", "vtab"] }
r2d2 = "0.8"
r2d2_sqlite = "0.25"

# Serialization
serde = { version = "1", features = ["derive"] }
serde_json = "1"
toml = "0.8"

# Error handling
thiserror = "2"
anyhow = "1"

# Logging
tracing = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter", "json"] }
tracing-appender = "0.2"

# Concurrency
dashmap = "6"
parking_lot = "0.12"

# IDs
ulid = "1"

# Misc
bytes = "1"
clap = { version = "4", features = ["derive"] }
dirs = "6"

# PTY (platform-specific)
# Windows: windows-rs for ConPTY
# Unix: nix for openpty
```

## Platform-Specific Dependencies

```toml
# In herd-daemon/Cargo.toml

[target.'cfg(windows)'.dependencies]
windows = { version = "0.58", features = [
    "Win32_System_Console",       # ConPTY: CreatePseudoConsole, etc.
    "Win32_System_Threading",     # Process creation with STARTUPINFOEX
    "Win32_System_JobObjects",    # Job objects for child process cleanup
    "Win32_Foundation",
    "Win32_Security",
    "Win32_System_Pipes",         # Named pipes for I/O
] }

[target.'cfg(unix)'.dependencies]
nix = { version = "0.29", features = ["pty", "signal", "process"] }
```

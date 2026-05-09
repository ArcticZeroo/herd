// ─── Configuration ──────────────────────────────────────────────────
//
// Two layers of config:
//
//   1. **Global** (`~/.config/herd/config.toml`)  — defaults that
//      apply to all projects unless overridden.
//
//   2. **Per-project** — inline in the global file under
//      `[[projects]]` array-of-tables.  A project entry can also
//      reference an external file via `config_path`.
//
// The TOML schema is defined by the `*Config` structs and read via
// `serde`.  Validation happens in `HerdConfig::load()`.

pub mod schema;

pub use schema::*;

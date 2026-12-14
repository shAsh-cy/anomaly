//! Database adapters implementing `anomaly_target::Target`: PostgreSQL,
//! SQLite, Turso (in process and in a child process), the Cloudflare
//! Worker HTTP contract and libSQL over Hrana HTTP. Each declares its
//! capabilities; unsupported operations are declared, never skipped.
#![forbid(unsafe_code)]

pub mod budgets;
pub mod common;
pub mod driver;
#[cfg(feature = "http")]
pub mod http;
pub mod sql;

#[cfg(all(feature = "http", feature = "sqlite"))]
pub mod libsql;
#[cfg(feature = "postgres")]
pub mod pg;
#[cfg(feature = "sqlite")]
pub mod sqlite;
#[cfg(all(feature = "turso", feature = "sqlite"))]
pub mod turso;
#[cfg(all(feature = "http", feature = "sqlite"))]
pub mod worker;

pub use common::Schema;

pub use taskhud_core::db::*;

#[cfg(test)]
pub(crate) fn open_test_db() -> rusqlite::Connection {
    taskhud_core::db::open_in_memory_database().expect("open in-memory SQLite test database")
}

//! One value that outlives the process, in whatever storage a host links.
pub trait Record: Send {
    fn read(&self) -> Result<Option<Vec<u8>>, String>;
    /// Replace the value. A later read sees the old value or this one.
    fn write(&mut self, value: &[u8]) -> Result<(), String>;
}

#[cfg(all(target_os = "linux", any(feature = "sends", feature = "local")))]
pub(crate) mod database {
    use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
    use exact_store_sqlite::{Sqlite, SqliteDirectory};
    use std::path::Path;

    /// One key of a database that this process holds alone.
    pub(crate) struct Entry(Sqlite, &'static [u8]);

    impl Entry {
        pub(crate) fn open(dir: &Path, key: &'static [u8]) -> Result<Self, String> {
            let db = SqliteDirectory.open(dir, 1).map_err(|e| e.to_string())?;
            Ok(Self(db, key))
        }
    }

    impl super::Record for Entry {
        fn read(&self) -> Result<Option<Vec<u8>>, String> {
            self.0.get(self.1).map_err(|e| e.to_string())
        }

        fn write(&mut self, value: &[u8]) -> Result<(), String> {
            let put = Operation::Put(self.1.into(), value.into());
            let batch = Batch::new([put]).map_err(|e| e.to_string())?;
            let kept = self.0.commit(&batch, Durability::Strict);
            kept.map_err(|e| e.to_string())
        }
    }
}

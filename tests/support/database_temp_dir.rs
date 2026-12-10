use std::io::ErrorKind;
use std::path::Path;
use std::time::{Duration, Instant};

use tempfile::{Builder, TempDir};

pub(crate) struct DatabaseTempDir(Option<TempDir>);

impl DatabaseTempDir {
    pub(crate) fn new(prefix: &str) -> Self {
        let dir = Builder::new()
            .prefix(prefix)
            .tempdir()
            .expect("create test database directory");
        Self(Some(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.as_ref().expect("test database directory").path()
    }
}

impl Drop for DatabaseTempDir {
    fn drop(&mut self) {
        let Some(dir) = self.0.take() else {
            return;
        };
        let path = dir.path().to_path_buf();
        let mut result = dir.close();
        let deadline = Instant::now() + Duration::from_secs(2);
        // The Store's SQLite writer closes on its own thread after the sender is dropped.
        while result.is_err() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            result = std::fs::remove_dir_all(&path);
            if result
                .as_ref()
                .is_err_and(|error| error.kind() == ErrorKind::NotFound)
            {
                return;
            }
        }
        if let Err(error) = result {
            let message = format!("remove test database directory {}: {error}", path.display());
            if std::thread::panicking() {
                eprintln!("{message}");
            } else {
                panic!("{message}");
            }
        }
    }
}

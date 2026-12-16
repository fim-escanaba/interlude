use std::path::PathBuf;

/// Where Interlude keeps its files.
///
/// - `INTERLUDE_DATA_DIR`: overrides the data folder.
/// - Otherwise: a `data` folder next to the program in release builds
///   (`C:\Program Files\FIM District Escanaba Event\Interlude\data`, which the
///   installer lets every user change), and `./data` in debug builds.
#[derive(Debug, Clone)]
pub struct Config {
    pub data_dir: PathBuf,
}

impl Config {
    pub fn from_env() -> Self {
        let data_dir = match std::env::var_os("INTERLUDE_DATA_DIR") {
            Some(dir) if !dir.is_empty() => PathBuf::from(dir),
            _ => default_data_dir(),
        };
        Self { data_dir }
    }

    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("interlude.db")
    }

    pub fn log_path(&self) -> PathBuf {
        self.data_dir.join("interlude.log")
    }

    /// The ad library's audio files.
    pub fn ads_dir(&self) -> PathBuf {
        self.data_dir.join("ads")
    }

    /// Creates the data folder and the folders inside it.
    pub fn create_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(self.ads_dir())
    }
}

fn default_data_dir() -> PathBuf {
    if cfg!(debug_assertions) {
        return PathBuf::from("data");
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("data")))
        .unwrap_or_else(|| PathBuf::from("data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_inside_the_data_dir() {
        let config = Config { data_dir: PathBuf::from("x") };
        assert_eq!(config.database_path(), PathBuf::from("x").join("interlude.db"));
        assert_eq!(config.log_path(), PathBuf::from("x").join("interlude.log"));
        assert_eq!(config.ads_dir(), PathBuf::from("x").join("ads"));
    }

    #[test]
    fn create_dirs_makes_the_ads_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let config = Config { data_dir: tmp.path().join("data") };
        config.create_dirs().unwrap();
        assert!(config.ads_dir().is_dir());
    }
}

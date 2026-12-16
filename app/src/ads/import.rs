//! Adding files to the ad library: measure, copy into `data\ads\`, record.

use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::SqlitePool;

use crate::ads::{self, Ad, NewAd};
use crate::audio::analyze::{self, EXTENSIONS};
use crate::audio::gain::normalize_gain_db;

/// What happened to one file.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub path: String,
    pub file_name: String,
    /// The new ad, if it was added.
    pub ad: Option<Ad>,
    /// Why it wasn't, for the user.
    pub error: Option<String>,
}

/// Sent before each file is measured.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    /// 1-based.
    pub current: usize,
    pub total: usize,
    pub file_name: String,
}

/// Adds each file in turn. One file failing doesn't stop the rest.
pub async fn import(
    pool: &SqlitePool,
    ads_dir: &Path,
    paths: &[String],
    target_lufs: f64,
    mut progress: impl FnMut(ImportProgress),
) -> Vec<ImportResult> {
    let mut results = Vec::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        let source = PathBuf::from(path);
        let file_name = source.file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
        progress(ImportProgress { current: i + 1, total: paths.len(), file_name: file_name.clone() });

        let outcome = import_one(pool, ads_dir, &source, &file_name, target_lufs).await;
        if let Err(error) = &outcome {
            tracing::warn!(file = file_name, error, "couldn't add ad");
        }
        let (ad, error) = match outcome {
            Ok(ad) => (Some(ad), None),
            Err(error) => (None, Some(error)),
        };
        results.push(ImportResult { path: path.clone(), file_name, ad, error });
    }
    results
}

async fn import_one(
    pool: &SqlitePool,
    ads_dir: &Path,
    source: &Path,
    file_name: &str,
    target_lufs: f64,
) -> Result<Ad, String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| EXTENSIONS.contains(&e.as_str()))
        .ok_or_else(|| format!("Only {} files can be added.", EXTENSIONS.join(", ").to_uppercase()))?;
    if !source.is_file() {
        return Err("The file doesn't exist.".into());
    }

    let measured = source.to_path_buf();
    let analysis = tokio::task::spawn_blocking(move || analyze::analyze(&measured))
        .await
        .map_err(|e| format!("Couldn't measure the file: {e}"))??;

    let stored_name = format!("{}.{ext}", uuid::Uuid::new_v4());
    let stored = ads_dir.join(&stored_name);
    tokio::fs::copy(source, &stored)
        .await
        .map_err(|e| format!("Couldn't copy the file into the library: {e}"))?;

    let title = default_title(source);
    let new_ad = NewAd {
        title: &title,
        original_filename: file_name,
        stored_name: &stored_name,
        duration_ms: analysis.duration_ms,
        loudness_lufs: analysis.loudness_lufs,
        true_peak_dbtp: analysis.true_peak_dbtp,
        gain_db: normalize_gain_db(target_lufs, analysis.loudness_lufs),
    };
    match ads::insert(pool, &new_ad).await {
        Ok(ad) => {
            tracing::info!(
                id = ad.id,
                title = ad.title,
                lufs = format!("{:.1}", ad.loudness_lufs),
                peak = format!("{:.1}", ad.true_peak_dbtp),
                "ad added"
            );
            Ok(ad)
        }
        Err(err) => {
            let _ = tokio::fs::remove_file(&stored).await;
            tracing::error!(%err, "couldn't record an ad");
            Err("Couldn't save the ad to the library.".into())
        }
    }
}

/// The file name without its extension, trimmed to a valid title.
fn default_title(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default();
    let stem: String = stem.chars().take(ads::MAX_TITLE_LEN).collect();
    if stem.trim().is_empty() { "Untitled ad".into() } else { stem.trim().to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::testutil::{sine, write_wav};
    use crate::storage::db::test_pool;

    #[tokio::test]
    async fn imports_a_wav_and_rejects_bad_files() {
        let (tmp, pool) = test_pool().await;
        let ads_dir = tmp.path().join("ads");
        std::fs::create_dir(&ads_dir).unwrap();
        let sources = tmp.path().join("src");
        std::fs::create_dir(&sources).unwrap();

        let good = sources.join("Pizza Place.WAV");
        write_wav(&good, 44_100, 1, &sine(44_100, 1, 1000.0, 0.25, 2.0));
        let text = sources.join("readme.txt");
        std::fs::write(&text, "hello").unwrap();
        let fake = sources.join("fake.mp3");
        std::fs::write(&fake, "not audio").unwrap();

        let paths: Vec<String> = [&good, &text, &fake].iter().map(|p| p.display().to_string()).collect();
        let mut seen = Vec::new();
        let results = import(&pool, &ads_dir, &paths, -16.0, |p| seen.push((p.current, p.total))).await;

        assert_eq!(seen, [(1, 3), (2, 3), (3, 3)]);
        let ad = results[0].ad.as_ref().expect("the WAV should import");
        assert_eq!(ad.title, "Pizza Place");
        assert_eq!(ad.original_filename, "Pizza Place.WAV");
        assert!(ad.stored_name.ends_with(".wav"));
        assert_eq!(ad.duration_ms, 2000);
        // Quarter-scale mono 1 kHz sine: −3.01 − 12.04 ≈ −15.05 LUFS.
        assert!((ad.loudness_lufs - -15.05).abs() < 0.5, "loudness {}", ad.loudness_lufs);
        assert!((ad.gain_db - (-16.0 - ad.loudness_lufs)).abs() < 1e-9);
        assert!(ad.path(&ads_dir).is_file(), "file copied");
        assert_eq!(ads::list(&pool).await.unwrap().len(), 1, "row written");

        assert!(results[1].error.as_deref().unwrap().contains("MP3, WAV, FLAC, OGG"));
        assert_eq!(results[2].error.as_deref(), Some("Not a supported audio file."));
        assert_eq!(std::fs::read_dir(&ads_dir).unwrap().count(), 1, "rejected files aren't copied");
    }

    #[test]
    fn titles_come_from_the_file_name() {
        assert_eq!(default_title(Path::new(r"C:\x\Joe's Diner - 30s.mp3")), "Joe's Diner - 30s");
        assert_eq!(default_title(Path::new("  .mp3")), "Untitled ad");
    }
}

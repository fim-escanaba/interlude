//! The ad library: the `ads` table and the files in `data\ads\`.

pub mod import;

use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::SqlitePool;

use crate::audio::gain::normalize_gain_db;

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Ad {
    pub id: i64,
    pub title: String,
    pub original_filename: String,
    pub stored_name: String,
    pub duration_ms: i64,
    pub loudness_lufs: f64,
    pub true_peak_dbtp: f64,
    pub gain_db: f64,
    pub enabled: bool,
    pub created_at: String,
}

impl Ad {
    pub fn path(&self, ads_dir: &Path) -> PathBuf {
        ads_dir.join(&self.stored_name)
    }
}

/// The longest title the library takes.
pub const MAX_TITLE_LEN: usize = 200;

/// `SELECT <every Ad column> FROM ads <rest>`, as a literal (sqlx wants those).
macro_rules! select_ads {
    ($rest:literal) => {
        concat!(
            "SELECT id, title, original_filename, stored_name, duration_ms, loudness_lufs, \
             true_peak_dbtp, gain_db, enabled, created_at FROM ads ",
            $rest
        )
    };
}

/// Every ad, newest first.
pub async fn list(pool: &SqlitePool) -> sqlx::Result<Vec<Ad>> {
    sqlx::query_as(select_ads!("ORDER BY created_at DESC, id DESC"))
        .fetch_all(pool)
        .await
}

pub async fn get(pool: &SqlitePool, id: i64) -> sqlx::Result<Option<Ad>> {
    sqlx::query_as(select_ads!("WHERE id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await
}

/// The ids of enabled ads.
pub async fn enabled_ids(pool: &SqlitePool) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar("SELECT id FROM ads WHERE enabled = 1 ORDER BY id").fetch_all(pool).await
}

pub struct NewAd<'a> {
    pub title: &'a str,
    pub original_filename: &'a str,
    pub stored_name: &'a str,
    pub duration_ms: u64,
    pub loudness_lufs: f64,
    pub true_peak_dbtp: f64,
    pub gain_db: f64,
}

pub async fn insert(pool: &SqlitePool, ad: &NewAd<'_>) -> sqlx::Result<Ad> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO ads (title, original_filename, stored_name, duration_ms, loudness_lufs, true_peak_dbtp, gain_db)
         VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(ad.title)
    .bind(ad.original_filename)
    .bind(ad.stored_name)
    .bind(ad.duration_ms as i64)
    .bind(ad.loudness_lufs)
    .bind(ad.true_peak_dbtp)
    .bind(ad.gain_db)
    .fetch_one(pool)
    .await?;
    Ok(get(pool, id).await?.expect("just inserted"))
}

/// A title as the user typed it, tidied, or why it can't be used.
pub fn clean_title(title: &str) -> Result<String, String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("The title can't be empty.".into());
    }
    if title.chars().count() > MAX_TITLE_LEN {
        return Err(format!("The title can be at most {MAX_TITLE_LEN} characters."));
    }
    Ok(title.to_string())
}

/// Renames and/or enables or disables an ad. `None` leaves a field as it is.
pub async fn update(
    pool: &SqlitePool,
    id: i64,
    title: Option<&str>,
    enabled: Option<bool>,
) -> Result<Ad, UpdateError> {
    let title = title.map(clean_title).transpose().map_err(UpdateError::Invalid)?;
    let updated = sqlx::query(
        "UPDATE ads SET title = COALESCE(?, title), enabled = COALESCE(?, enabled) WHERE id = ?",
    )
    .bind(title)
    .bind(enabled)
    .bind(id)
    .execute(pool)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(UpdateError::NotFound);
    }
    get(pool, id).await?.ok_or(UpdateError::NotFound)
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("{0}")]
    Invalid(String),
    #[error("That ad no longer exists.")]
    NotFound,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// Deletes an ad's row and its file. A file that's already gone is fine.
pub async fn remove(pool: &SqlitePool, ads_dir: &Path, id: i64) -> Result<(), UpdateError> {
    let ad = get(pool, id).await?.ok_or(UpdateError::NotFound)?;
    sqlx::query("DELETE FROM ads WHERE id = ?").bind(id).execute(pool).await?;
    match tokio::fs::remove_file(ad.path(ads_dir)).await {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        // The row is gone, so the ad is; a stray file only costs disk space.
        Err(err) => tracing::warn!(stored_name = ad.stored_name, %err, "couldn't delete an ad's file"),
    }
    tracing::info!(id, title = ad.title, "ad removed");
    Ok(())
}

/// Sets every ad's gain for a new loudness target, from the stored loudness.
pub async fn recompute_gains(pool: &SqlitePool, target_lufs: f64) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    let rows: Vec<(i64, f64)> = sqlx::query_as("SELECT id, loudness_lufs FROM ads").fetch_all(&mut *tx).await?;
    for (id, loudness) in rows {
        sqlx::query("UPDATE ads SET gain_db = ? WHERE id = ?")
            .bind(normalize_gain_db(target_lufs, loudness))
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::test_pool;

    async fn add(pool: &SqlitePool, title: &str, loudness: f64) -> Ad {
        let stored = format!("{title}.wav");
        insert(
            pool,
            &NewAd {
                title,
                original_filename: &stored,
                stored_name: &stored,
                duration_ms: 1000,
                loudness_lufs: loudness,
                true_peak_dbtp: -3.0,
                gain_db: normalize_gain_db(-16.0, loudness),
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn update_renames_and_toggles() {
        let (_tmp, pool) = test_pool().await;
        let ad = add(&pool, "a", -20.0).await;
        assert!(ad.enabled);

        let ad = update(&pool, ad.id, Some("  New name "), None).await.unwrap();
        assert_eq!(ad.title, "New name");
        let ad = update(&pool, ad.id, None, Some(false)).await.unwrap();
        assert!(!ad.enabled);
        assert_eq!(ad.title, "New name");
        assert!(enabled_ids(&pool).await.unwrap().is_empty());

        assert!(matches!(update(&pool, ad.id, Some(" "), None).await, Err(UpdateError::Invalid(_))));
        assert!(matches!(update(&pool, 999, None, Some(true)).await, Err(UpdateError::NotFound)));
    }

    #[tokio::test]
    async fn recompute_uses_stored_loudness() {
        let (_tmp, pool) = test_pool().await;
        let a = add(&pool, "a", -20.0).await;
        let b = add(&pool, "b", -40.0).await;
        assert_eq!(a.gain_db, 4.0);

        recompute_gains(&pool, -14.0).await.unwrap();
        assert_eq!(get(&pool, a.id).await.unwrap().unwrap().gain_db, 6.0);
        assert_eq!(get(&pool, b.id).await.unwrap().unwrap().gain_db, 12.0); // clamped
    }

    #[tokio::test]
    async fn remove_deletes_row_and_file() {
        let (tmp, pool) = test_pool().await;
        let ad = add(&pool, "a", -20.0).await;
        std::fs::write(ad.path(tmp.path()), b"x").unwrap();
        remove(&pool, tmp.path(), ad.id).await.unwrap();
        assert!(get(&pool, ad.id).await.unwrap().is_none());
        assert!(!ad.path(tmp.path()).exists());
        assert!(matches!(remove(&pool, tmp.path(), ad.id).await, Err(UpdateError::NotFound)));
    }
}

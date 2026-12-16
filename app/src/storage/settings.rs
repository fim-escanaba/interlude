//! Typed settings, stored as JSON in the `settings` table.
//!
//! Each settings group is a serde struct that implements [`Setting`]. Mark the
//! struct `#[serde(default)]` so fields added later, or missing from an older
//! row, take their defaults:
//!
//! ```ignore
//! #[derive(Serialize, Deserialize, Default)]
//! #[serde(default)]
//! pub struct ScheduleSettings { pub interval_minutes: u32 }
//!
//! impl Setting for ScheduleSettings { const KEY: &'static str = "schedule"; }
//!
//! let schedule: ScheduleSettings = settings::get(&pool).await?;
//! settings::put(&pool, &schedule).await?;
//! ```

use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::SqlitePool;

pub trait Setting: Serialize + DeserializeOwned + Default {
    /// The row's key in the `settings` table.
    const KEY: &'static str;
}

/// Reads a settings group, or its defaults when it was never saved. A row that
/// no longer parses is logged and replaced by the defaults (until the next save).
pub async fn get<S: Setting>(pool: &SqlitePool) -> sqlx::Result<S> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(S::KEY)
        .fetch_optional(pool)
        .await?;
    Ok(match value {
        None => S::default(),
        Some(json) => serde_json::from_str(&json).unwrap_or_else(|err| {
            tracing::warn!(key = S::KEY, %err, "stored settings are invalid; using defaults");
            S::default()
        }),
    })
}

/// Saves a settings group, replacing what was there.
pub async fn put<S: Setting>(pool: &SqlitePool, value: &S) -> anyhow::Result<()> {
    let json = serde_json::to_string(value)?;
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT (key) DO UPDATE
         SET value = excluded.value, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(S::KEY)
    .bind(json)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::storage::db::test_pool;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Example {
        interval: u32,
        name: String,
    }

    impl Default for Example {
        fn default() -> Self {
            Self { interval: 15, name: "default".into() }
        }
    }

    impl Setting for Example {
        const KEY: &'static str = "example";
    }

    #[tokio::test]
    async fn missing_row_gives_defaults() {
        let (_tmp, pool) = test_pool().await;
        assert_eq!(get::<Example>(&pool).await.unwrap(), Example::default());
    }

    #[tokio::test]
    async fn put_then_get_round_trips_and_overwrites() {
        let (_tmp, pool) = test_pool().await;
        put(&pool, &Example { interval: 5, name: "a".into() }).await.unwrap();
        put(&pool, &Example { interval: 7, name: "b".into() }).await.unwrap();
        assert_eq!(get::<Example>(&pool).await.unwrap(), Example { interval: 7, name: "b".into() });
    }

    #[tokio::test]
    async fn missing_fields_take_defaults() {
        let (_tmp, pool) = test_pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('example', '{\"interval\": 3}')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(get::<Example>(&pool).await.unwrap(), Example { interval: 3, name: "default".into() });
    }

    #[tokio::test]
    async fn invalid_json_gives_defaults() {
        let (_tmp, pool) = test_pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('example', 'not json')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(get::<Example>(&pool).await.unwrap(), Example::default());
    }
}

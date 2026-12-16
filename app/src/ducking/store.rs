//! The `duck_state` table: what a break changed, so a crash can be undone.

use sqlx::SqlitePool;

/// What kind of change a row records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowMode {
    Duck,
    Pause,
}

impl RowMode {
    fn as_str(self) -> &'static str {
        match self {
            RowMode::Duck => "duck",
            RowMode::Pause => "pause",
        }
    }
}

/// A change about to be made.
#[derive(Debug, Clone, PartialEq)]
pub struct NewRow {
    pub mode: RowMode,
    pub process_name: String,
    pub pid: Option<u32>,
    pub smtc_app_id: Option<String>,
    /// The session volume before ducking.
    pub original_volume: Option<f32>,
    /// The session volume the duck ends at.
    pub set_volume: Option<f32>,
}

/// A change that was made and not yet undone.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: i64,
    pub mode: RowMode,
    pub process_name: String,
    pub pid: Option<u32>,
    pub smtc_app_id: Option<String>,
    pub original_volume: Option<f32>,
    pub set_volume: Option<f32>,
}

#[derive(sqlx::FromRow)]
struct DbRow {
    id: i64,
    mode: String,
    process_name: String,
    pid: Option<i64>,
    smtc_app_id: Option<String>,
    original_volume: Option<f64>,
    set_volume: Option<f64>,
}

/// Records changes in one transaction and returns their ids, in order.
pub async fn insert(pool: &SqlitePool, rows: &[NewRow]) -> sqlx::Result<Vec<i64>> {
    let mut tx = pool.begin().await?;
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        let id = sqlx::query_scalar(
            "INSERT INTO duck_state (mode, process_name, pid, smtc_app_id, original_volume, set_volume)
             VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(row.mode.as_str())
        .bind(&row.process_name)
        .bind(row.pid.map(i64::from))
        .bind(&row.smtc_app_id)
        .bind(row.original_volume.map(f64::from))
        .bind(row.set_volume.map(f64::from))
        .fetch_one(&mut *tx)
        .await?;
        ids.push(id);
    }
    tx.commit().await?;
    Ok(ids)
}

/// Every row, oldest first.
pub async fn list(pool: &SqlitePool) -> sqlx::Result<Vec<Row>> {
    let rows: Vec<DbRow> = sqlx::query_as(
        "SELECT id, mode, process_name, pid, smtc_app_id, original_volume, set_volume
         FROM duck_state ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Row {
            id: r.id,
            mode: if r.mode == "pause" { RowMode::Pause } else { RowMode::Duck },
            process_name: r.process_name,
            pid: r.pid.and_then(|p| u32::try_from(p).ok()),
            smtc_app_id: r.smtc_app_id,
            original_volume: r.original_volume.map(|v| v as f32),
            set_volume: r.set_volume.map(|v| v as f32),
        })
        .collect())
}

pub async fn delete(pool: &SqlitePool, ids: &[i64]) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    for id in ids {
        sqlx::query("DELETE FROM duck_state WHERE id = ?").bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await
}

pub async fn clear(pool: &SqlitePool) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM duck_state").execute(pool).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::test_pool;

    fn duck(name: &str, pid: u32) -> NewRow {
        NewRow {
            mode: RowMode::Duck,
            process_name: name.into(),
            pid: Some(pid),
            smtc_app_id: None,
            original_volume: Some(0.8),
            set_volume: Some(0.142_262),
        }
    }

    #[tokio::test]
    async fn rows_round_trip_and_delete() {
        let (_tmp, pool) = test_pool().await;
        let ids = insert(&pool, &[duck("Spotify.exe", 42), duck("vlc.exe", 7)]).await.unwrap();
        let rows = list(&pool).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), ids);
        assert_eq!(rows[0].process_name, "Spotify.exe");
        assert_eq!(rows[0].pid, Some(42));
        assert_eq!(rows[0].mode, RowMode::Duck);
        assert!((rows[0].set_volume.unwrap() - 0.142_262).abs() < 1e-6);

        delete(&pool, &ids[..1]).await.unwrap();
        assert_eq!(list(&pool).await.unwrap().len(), 1);
        clear(&pool).await.unwrap();
        assert!(list(&pool).await.unwrap().is_empty());
    }
}

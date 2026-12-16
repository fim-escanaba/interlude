//! The play log: one row per ad played, and CSV export.

use std::path::Path;

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::storage::time::{from_db, to_db};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
pub enum Outcome {
    Completed,
    Skipped,
    Stopped,
    Failed,
}

/// What started the break the ad played in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "TEXT", rename_all = "snake_case")]
pub enum Trigger {
    Schedule,
    ManualBreak,
    ManualAd,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Skipped => "Skipped",
            Self::Stopped => "Stopped",
            Self::Failed => "Failed",
        }
    }
}

impl Trigger {
    pub fn label(self) -> &'static str {
        match self {
            Self::Schedule => "Schedule",
            Self::ManualBreak => "Play break now",
            Self::ManualAd => "Play this ad",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Play {
    pub id: i64,
    pub ad_id: Option<i64>,
    pub ad_title: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub outcome: Outcome,
    pub trigger: Trigger,
    pub error: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    ad_id: Option<i64>,
    ad_title: String,
    started_at: String,
    ended_at: String,
    outcome: Outcome,
    trigger: Trigger,
    error: Option<String>,
}

impl From<Row> for Play {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            ad_id: r.ad_id,
            ad_title: r.ad_title,
            started_at: from_db(&r.started_at).unwrap_or_default(),
            ended_at: from_db(&r.ended_at).unwrap_or_default(),
            outcome: r.outcome,
            trigger: r.trigger,
            error: r.error,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewPlay {
    pub ad_id: Option<i64>,
    pub ad_title: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub outcome: Outcome,
    pub trigger: Trigger,
    pub error: Option<String>,
}

pub async fn record(pool: &SqlitePool, play: &NewPlay) -> sqlx::Result<()> {
    sqlx::query(
        r#"INSERT INTO plays (ad_id, ad_title, started_at, ended_at, outcome, "trigger", error)
           VALUES (?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(play.ad_id)
    .bind(&play.ad_title)
    .bind(to_db(play.started_at))
    .bind(to_db(play.ended_at))
    .bind(play.outcome)
    .bind(play.trigger)
    .bind(&play.error)
    .execute(pool)
    .await?;
    Ok(())
}

/// The most rows `list` returns when no limit is given.
pub const DEFAULT_LIMIT: u32 = 1000;

/// Plays that started in `[from, to)`, newest first.
pub async fn list(
    pool: &SqlitePool,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    limit: Option<u32>,
) -> sqlx::Result<Vec<Play>> {
    let rows: Vec<Row> = sqlx::query_as(
        r#"SELECT id, ad_id, ad_title, started_at, ended_at, outcome, "trigger", error FROM plays
           WHERE (?1 IS NULL OR started_at >= ?1) AND (?2 IS NULL OR started_at < ?2)
           ORDER BY started_at DESC, id DESC
           LIMIT ?3"#,
    )
    .bind(from.map(to_db))
    .bind(to.map(to_db))
    .bind(i64::from(limit.unwrap_or(DEFAULT_LIMIT)))
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Play::from).collect())
}

/// Writes plays in `[from, to)`, oldest first, to a CSV file that Excel opens
/// correctly (UTF-8 with a byte-order mark; times in local time). Returns the
/// number of plays written.
pub async fn export_csv(
    pool: &SqlitePool,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    path: &Path,
) -> anyhow::Result<usize> {
    let mut plays = list(pool, from, to, Some(u32::MAX)).await?;
    plays.reverse();
    let bytes = to_csv(&plays, |t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string())?;
    tokio::fs::write(path, bytes).await?;
    Ok(plays.len())
}

fn to_csv(plays: &[Play], time: impl Fn(DateTime<Utc>) -> String) -> anyhow::Result<Vec<u8>> {
    let mut out = "\u{feff}".as_bytes().to_vec();
    {
        let mut writer = csv::Writer::from_writer(&mut out);
        writer.write_record(["Started", "Ended", "Seconds", "Ad", "Outcome", "Trigger", "Error"])?;
        for p in plays {
            let seconds = (p.ended_at - p.started_at).num_milliseconds() as f64 / 1000.0;
            writer.write_record([
                time(p.started_at),
                time(p.ended_at),
                format!("{seconds:.1}"),
                p.ad_title.clone(),
                p.outcome.label().to_string(),
                p.trigger.label().to_string(),
                p.error.clone().unwrap_or_default(),
            ])?;
        }
        writer.flush()?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;
    use crate::storage::db::test_pool;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 6, 1, h, m, 0).unwrap()
    }

    async fn add(pool: &SqlitePool, title: &str, start: DateTime<Utc>, outcome: Outcome) {
        record(
            pool,
            &NewPlay {
                ad_id: None,
                ad_title: title.into(),
                started_at: start,
                ended_at: start + chrono::Duration::seconds(30),
                outcome,
                trigger: Trigger::Schedule,
                error: (outcome == Outcome::Failed).then(|| "boom".into()),
            },
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn lists_newest_first_within_the_range() {
        let (_tmp, pool) = test_pool().await;
        add(&pool, "a", at(9, 0), Outcome::Completed).await;
        add(&pool, "b", at(10, 0), Outcome::Skipped).await;
        add(&pool, "c", at(11, 0), Outcome::Failed).await;

        let all = list(&pool, None, None, None).await.unwrap();
        assert_eq!(all.iter().map(|p| p.ad_title.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
        assert_eq!(all[0].error.as_deref(), Some("boom"));
        assert_eq!(all[1].outcome, Outcome::Skipped);

        let some = list(&pool, Some(at(10, 0)), Some(at(11, 0)), None).await.unwrap();
        assert_eq!(some.len(), 1);
        assert_eq!(some[0].ad_title, "b");
        assert_eq!(list(&pool, None, None, Some(2)).await.unwrap().len(), 2);
    }

    #[test]
    fn csv_has_a_bom_header_and_quoted_fields() {
        let play = Play {
            id: 1,
            ad_id: Some(3),
            ad_title: "Joe's \"Best\" Pizza, Inc".into(),
            started_at: at(9, 0),
            ended_at: at(9, 0) + chrono::Duration::milliseconds(29_500),
            outcome: Outcome::Completed,
            trigger: Trigger::ManualAd,
            error: None,
        };
        let bytes = to_csv(&[play], |t| t.format("%H:%M:%S").to_string()).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with('\u{feff}'));
        let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
        assert_eq!(lines[0], "Started,Ended,Seconds,Ad,Outcome,Trigger,Error");
        assert_eq!(lines[1], r#"09:00:00,09:00:29,29.5,"Joe's ""Best"" Pizza, Inc",Completed,Play this ad,"#);
    }
}

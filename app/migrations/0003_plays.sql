-- Every ad played. ad_id goes NULL when the ad is removed; ad_title keeps the
-- name it had. Times are UTC, '%Y-%m-%dT%H:%M:%fZ' (fixed width, so they
-- compare as text).
CREATE TABLE plays (
    id         INTEGER PRIMARY KEY,
    ad_id      INTEGER NULL REFERENCES ads (id) ON DELETE SET NULL,
    ad_title   TEXT    NOT NULL,
    started_at TEXT    NOT NULL,
    ended_at   TEXT    NOT NULL,
    outcome    TEXT    NOT NULL CHECK (outcome IN ('completed', 'skipped', 'stopped', 'failed')),
    "trigger"  TEXT    NOT NULL CHECK ("trigger" IN ('schedule', 'manual_break', 'manual_ad')),
    error      TEXT    NULL
);

CREATE INDEX plays_started_at ON plays (started_at);

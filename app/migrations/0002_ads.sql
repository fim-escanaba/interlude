-- The ad library. Files live in data\ads\<stored_name>.
CREATE TABLE ads (
    id                INTEGER PRIMARY KEY,
    title             TEXT    NOT NULL,
    original_filename TEXT    NOT NULL,
    stored_name       TEXT    NOT NULL UNIQUE,
    duration_ms       INTEGER NOT NULL,
    -- Integrated loudness (EBU R128) and true peak, measured once on import.
    loudness_lufs     REAL    NOT NULL,
    true_peak_dbtp    REAL    NOT NULL,
    -- Loudness normalization to the target: recomputed when the target changes.
    gain_db           REAL    NOT NULL,
    enabled           INTEGER NOT NULL DEFAULT 1,
    created_at        TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

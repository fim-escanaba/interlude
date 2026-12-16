-- App settings, one row per settings group. `value` is JSON for a serde struct
-- in src/storage/settings.rs; fields missing from it take their defaults.
CREATE TABLE settings (
    key        TEXT PRIMARY KEY NOT NULL,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

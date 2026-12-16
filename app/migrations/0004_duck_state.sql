-- What a break changed in other apps, written before changing it and deleted
-- once it's undone. Rows left at startup mean the app died mid-break: they're
-- restored, then cleared. mode 'duck' rows hold session volumes (0.0-1.0);
-- 'pause' rows the media session Interlude paused.
CREATE TABLE duck_state (
    id              INTEGER PRIMARY KEY,
    mode            TEXT    NOT NULL CHECK (mode IN ('duck', 'pause')),
    process_name    TEXT    NOT NULL,
    pid             INTEGER NULL,
    smtc_app_id     TEXT    NULL,
    original_volume REAL    NULL,
    set_volume      REAL    NULL,
    created_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

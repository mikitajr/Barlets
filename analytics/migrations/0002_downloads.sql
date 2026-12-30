-- Only the public release tag and two per-asset counters are cached here.
CREATE TABLE IF NOT EXISTS downloads (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
    updated_at INTEGER NOT NULL,
    counts TEXT NOT NULL CHECK(length(counts) <= 131072)
) STRICT;

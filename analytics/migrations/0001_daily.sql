-- The only table containing a random, single-day deduplication key.
CREATE TABLE IF NOT EXISTS daily (
    day INTEGER NOT NULL,
    day_id TEXT NOT NULL CHECK(length(day_id) = 32 AND day_id NOT GLOB '*[^0-9a-f]*'),
    revision INTEGER NOT NULL CHECK(revision IN (1, 2)),
    app_version TEXT NOT NULL CHECK(length(app_version) BETWEEN 5 AND 17),
    distribution TEXT NOT NULL CHECK(distribution IN ('installed', 'portable', 'standalone')),
    first_run INTEGER NOT NULL CHECK(first_run IN (0, 1)),
    starts INTEGER NOT NULL CHECK(starts BETWEEN 0 AND 255),
    modules INTEGER NOT NULL CHECK(modules BETWEEN 0 AND 255),
    PRIMARY KEY (day, day_id)
) STRICT, WITHOUT ROWID;

-- A dashboard read scales with versions and days, not the number of users.
CREATE TABLE IF NOT EXISTS totals (
    day INTEGER NOT NULL,
    app_version TEXT NOT NULL,
    distribution TEXT NOT NULL,
    reporting INTEGER NOT NULL,
    active INTEGER NOT NULL,
    first_seen INTEGER NOT NULL,
    launches INTEGER NOT NULL,
    m0 INTEGER NOT NULL,
    m1 INTEGER NOT NULL,
    m2 INTEGER NOT NULL,
    m3 INTEGER NOT NULL,
    m4 INTEGER NOT NULL,
    m5 INTEGER NOT NULL,
    m6 INTEGER NOT NULL,
    m7 INTEGER NOT NULL,
    PRIMARY KEY (day, app_version, distribution)
) STRICT, WITHOUT ROWID;

-- D1 runs these updates in the same statement as the deduplicating write.
CREATE TRIGGER IF NOT EXISTS daily_added AFTER INSERT ON daily
BEGIN
    INSERT INTO totals (day, app_version, distribution, reporting, active, first_seen, launches,
        m0, m1, m2, m3, m4, m5, m6, m7)
    VALUES (NEW.day, NEW.app_version, NEW.distribution, 1, NEW.modules <> 0, NEW.first_run, NEW.starts,
        (NEW.modules >> 0) & 1,
        (NEW.modules >> 1) & 1,
        (NEW.modules >> 2) & 1,
        (NEW.modules >> 3) & 1,
        (NEW.modules >> 4) & 1,
        (NEW.modules >> 5) & 1,
        (NEW.modules >> 6) & 1,
        (NEW.modules >> 7) & 1)
    ON CONFLICT(day, app_version, distribution) DO UPDATE SET
        reporting = reporting + 1,
        active = active + excluded.active,
        first_seen = first_seen + excluded.first_seen,
        launches = launches + excluded.launches,
        m0 = m0 + excluded.m0,
        m1 = m1 + excluded.m1,
        m2 = m2 + excluded.m2,
        m3 = m3 + excluded.m3,
        m4 = m4 + excluded.m4,
        m5 = m5 + excluded.m5,
        m6 = m6 + excluded.m6,
        m7 = m7 + excluded.m7;
END;

CREATE TRIGGER IF NOT EXISTS daily_finalized AFTER UPDATE OF revision ON daily
BEGIN
    UPDATE totals SET
        active = active + (NEW.modules <> 0) - (OLD.modules <> 0),
        launches = launches + NEW.starts - OLD.starts,
        m0 = m0 + (((NEW.modules & ~OLD.modules) >> 0) & 1),
        m1 = m1 + (((NEW.modules & ~OLD.modules) >> 1) & 1),
        m2 = m2 + (((NEW.modules & ~OLD.modules) >> 2) & 1),
        m3 = m3 + (((NEW.modules & ~OLD.modules) >> 3) & 1),
        m4 = m4 + (((NEW.modules & ~OLD.modules) >> 4) & 1),
        m5 = m5 + (((NEW.modules & ~OLD.modules) >> 5) & 1),
        m6 = m6 + (((NEW.modules & ~OLD.modules) >> 6) & 1),
        m7 = m7 + (((NEW.modules & ~OLD.modules) >> 7) & 1)
    WHERE day = OLD.day AND app_version = OLD.app_version AND distribution = OLD.distribution;
END;

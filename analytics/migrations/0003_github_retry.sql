-- One shared cooldown for GitHub's anonymous API limit. No visitor identity.
CREATE TABLE IF NOT EXISTS github_retry (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    retry_at INTEGER NOT NULL
) STRICT;

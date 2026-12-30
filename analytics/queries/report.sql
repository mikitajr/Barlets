INSERT INTO daily(day, day_id, revision, app_version, distribution, first_run, starts, modules)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
ON CONFLICT(day, day_id) DO UPDATE SET
    revision = excluded.revision,
    starts = max(daily.starts, excluded.starts),
    modules = daily.modules | excluded.modules
WHERE excluded.revision > daily.revision;

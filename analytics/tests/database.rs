//! Exercise the actual D1 migration, parameterized upsert and expiry rules on SQLite.
use rusqlite::{Connection, params};

const SCHEMA: &str = include_str!("../migrations/0001_daily.sql");
const WRITE: &str = include_str!("../queries/report.sql");
const EXPIRE: &str = include_str!("../queries/expire.sql");

fn setup() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    for _ in 0..2 {
        c.execute_batch(SCHEMA).unwrap();
        c.execute_batch(include_str!("../migrations/0002_downloads.sql"))
            .unwrap();
        c.execute_batch(include_str!("../migrations/0003_github_retry.sql"))
            .unwrap();
    }
    c
}

fn read(c: &Connection, day: i64) -> Vec<i64> {
    c.query_row("SELECT reporting,active,first_seen,launches,m0,m1,m2,m3,m4,m5,m6,m7 FROM totals WHERE day=?1", [day], |row| (0..12).map(|i|row.get(i)).collect()).unwrap()
}

#[test]
fn idempotent_aggregation_including_lost_and_reordered_acknowledgements() {
    let c = setup();
    let push = |id: &str, rev: i64, starts: i64, bits: i64, first: i64| {
        c.execute(
            WRITE,
            params![21000, id, rev, "0.1.4", "installed", first, starts, bits],
        )
        .unwrap();
    };
    let a = "00000000000000000000000000000001";
    let b = "00000000000000000000000000000002";
    push(a, 1, 1, 0, 1);
    push(a, 1, 2, 32, 1);
    assert_eq!(read(&c, 21000), [1, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    push(a, 2, 3, 33, 1);
    push(a, 1, 7, 128, 0);
    push(a, 2, 3, 33, 1);
    push(b, 2, 0, 255, 0);
    push(b, 1, 1, 0, 1);
    assert_eq!(read(&c, 21000), [2, 2, 1, 3, 2, 1, 1, 1, 1, 2, 1, 1]);
}

#[test]
fn revisions_cannot_reassign_or_decrease_counts_and_cleanup_keeps_rollups() {
    let c = setup();
    let id = "00000000000000000000000000000001";
    c.execute(WRITE, params![20999, id, 1, "0.1.4", "portable", 1, 3, 129])
        .unwrap();
    c.execute(WRITE, params![20999, id, 2, "0.1.4", "installed", 0, 1, 32])
        .unwrap();
    c.execute(WRITE, params![21000, id, 1, "0.1.4", "installed", 0, 1, 0])
        .unwrap();
    assert_eq!(read(&c, 20999), [1, 1, 1, 3, 1, 0, 0, 0, 0, 1, 0, 1]);
    assert_eq!(c.execute(EXPIRE, [21000]).unwrap(), 1);
    assert_eq!(
        c.query_row("SELECT day FROM daily", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        21000
    );
    assert_eq!(read(&c, 20999), [1, 1, 1, 3, 1, 0, 0, 0, 0, 1, 0, 1]);
    assert_eq!(
        c.query_row(
            "SELECT distribution FROM totals WHERE day=20999",
            [],
            |row| row.get::<_, String>(0)
        )
        .unwrap(),
        "portable"
    );
}

/// Exercise all eight feature flags, alternating the order of the two
/// revisions and replaying each one. The rollups must be independent of
/// network delivery order. Github caches must survive expiry unchanged.
#[test]
fn retry_storms_keep_daily_totals_and_release_counters_independent() {
    let c = setup();
    c.execute("INSERT INTO downloads VALUES(1,1,'[]')", [])
        .unwrap();
    c.execute("INSERT INTO github_retry VALUES(1,100)", [])
        .unwrap();
    let mut statement = c.prepare(WRITE).unwrap();
    for day in [21000, 21001] {
        for mask in 0..=255 {
            let id = format!("{mask:032x}");
            let order = if mask % 2 == 0 {
                [1, 2, 2, 1]
            } else {
                [2, 1, 1, 2]
            };
            for revision in order {
                let (starts, bits) = if revision == 1 {
                    (1, mask & 3)
                } else {
                    (3, mask)
                };
                statement
                    .execute(params![
                        day,
                        id,
                        revision,
                        "0.1.4",
                        "installed",
                        0,
                        starts,
                        bits
                    ])
                    .unwrap();
            }
        }
    }
    let expected = [256, 255, 0, 768, 128, 128, 128, 128, 128, 128, 128, 128];
    for day in [21000, 21001] {
        assert_eq!(read(&c, day), expected);
    }
    for count in [128, 128, 0] {
        assert_eq!(c.execute(EXPIRE, [21001]).unwrap(), count);
    }
    assert_eq!(read(&c, 21000), expected);
    assert_eq!(read(&c, 21001), expected);
    let scalar = |sql| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(scalar("SELECT count(*) FROM daily"), 256);
    assert_eq!(scalar("SELECT min(day) FROM daily"), 21001);
    assert_eq!(scalar("SELECT updated_at FROM downloads"), 1);
    assert_eq!(scalar("SELECT retry_at FROM github_retry"), 100);
}

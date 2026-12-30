//! The database: one SQLite file.

use rusqlite::Connection;

const SCHEMA: &str = "
CREATE TABLE meta(k TEXT PRIMARY KEY, v TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE organization(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  silence_hours INTEGER NOT NULL DEFAULT 72, webhook_url TEXT NOT NULL DEFAULT '', webhook_secret TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL);
-- organization_id is empty for the super admin
CREATE TABLE user(id INTEGER PRIMARY KEY, organization_id INTEGER REFERENCES organization ON DELETE CASCADE, email TEXT NOT NULL UNIQUE COLLATE NOCASE,
  name TEXT NOT NULL, pass TEXT NOT NULL, admin INTEGER NOT NULL, email_alerts INTEGER NOT NULL DEFAULT 1, created INTEGER NOT NULL);
CREATE INDEX user_organization ON user(organization_id);
CREATE TABLE session(hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES user ON DELETE CASCADE, expires INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX session_user ON session(user_id);
CREATE TABLE token(hash TEXT PRIMARY KEY, kind TEXT NOT NULL, data TEXT NOT NULL, expires INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE telegram(id INTEGER PRIMARY KEY, organization_id INTEGER NOT NULL REFERENCES organization ON DELETE CASCADE, chat_id INTEGER NOT NULL, title TEXT NOT NULL, UNIQUE(organization_id, chat_id));
CREATE TABLE computer(id INTEGER PRIMARY KEY, organization_id INTEGER NOT NULL REFERENCES organization ON DELETE CASCADE, key_hash TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL, branch TEXT NOT NULL DEFAULT '', os TEXT NOT NULL DEFAULT '', version TEXT NOT NULL DEFAULT '', joined INTEGER NOT NULL, last_seen INTEGER NOT NULL,
  every INTEGER NOT NULL DEFAULT 300, stream TEXT NOT NULL DEFAULT '', seq INTEGER NOT NULL DEFAULT 0, verdict TEXT NOT NULL DEFAULT 'UNKNOWN',
  snapshot TEXT NOT NULL DEFAULT 'null', limits TEXT NOT NULL DEFAULT 'null', remote_ok INTEGER NOT NULL DEFAULT 0, blocked INTEGER NOT NULL DEFAULT 0,
  accepted INTEGER NOT NULL DEFAULT 0, pair TEXT NOT NULL);
CREATE INDEX computer_organization ON computer(organization_id);
CREATE TABLE series(id INTEGER PRIMARY KEY, computer_id INTEGER NOT NULL REFERENCES computer ON DELETE CASCADE, kind TEXT NOT NULL, item TEXT NOT NULL, UNIQUE(computer_id, kind, item));
CREATE TABLE point(series_id INTEGER NOT NULL REFERENCES series ON DELETE CASCADE, at INTEGER NOT NULL, v REAL NOT NULL, PRIMARY KEY(series_id, at)) WITHOUT ROWID;
CREATE TABLE day(series_id INTEGER NOT NULL REFERENCES series ON DELETE CASCADE, day INTEGER NOT NULL, lo REAL NOT NULL, hi REAL NOT NULL, total REAL NOT NULL, n INTEGER NOT NULL, PRIMARY KEY(series_id, day)) WITHOUT ROWID;
CREATE TABLE disk(id INTEGER PRIMARY KEY, organization_id INTEGER NOT NULL REFERENCES organization ON DELETE CASCADE, computer_id INTEGER NOT NULL REFERENCES computer ON DELETE CASCADE,
  item TEXT NOT NULL, serial TEXT NOT NULL, model TEXT NOT NULL, kind TEXT NOT NULL, size_gb REAL, first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL, present INTEGER NOT NULL,
  health REAL, temp REAL, wear REAL, hours INTEGER, life TEXT, UNIQUE(computer_id, item));
CREATE INDEX disk_organization ON disk(organization_id);
CREATE TABLE event(id INTEGER PRIMARY KEY, computer_id INTEGER NOT NULL REFERENCES computer ON DELETE CASCADE, item TEXT NOT NULL, text TEXT NOT NULL,
  started INTEGER NOT NULL, ended INTEGER, told INTEGER NOT NULL DEFAULT 0, told_end INTEGER NOT NULL DEFAULT 0);
CREATE INDEX event_computer ON event(computer_id, started);
CREATE UNIQUE INDEX event_open ON event(computer_id, item) WHERE ended IS NULL;
CREATE TABLE change(id INTEGER PRIMARY KEY, computer_id INTEGER NOT NULL REFERENCES computer ON DELETE CASCADE, who TEXT NOT NULL, created INTEGER NOT NULL,
  item TEXT NOT NULL, key TEXT NOT NULL, label TEXT NOT NULL, value TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'waiting', error TEXT NOT NULL DEFAULT '', done INTEGER);
CREATE INDEX change_computer ON change(computer_id, id);
CREATE TABLE outbox(id INTEGER PRIMARY KEY, organization_id INTEGER REFERENCES organization ON DELETE CASCADE, channel TEXT NOT NULL, target TEXT NOT NULL, subject TEXT NOT NULL,
  body TEXT NOT NULL, created INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, next INTEGER NOT NULL, error TEXT NOT NULL DEFAULT '');
CREATE INDEX outbox_next ON outbox(next);
";

pub fn open(path: &str) -> rusqlite::Result<Connection> {
    let mut c = Connection::open(path)?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;")?;
    let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version == 0 {
        let t = c.transaction()?;
        t.execute_batch(SCHEMA)?;
        t.execute_batch("PRAGMA user_version=1")?;
        t.commit()?;
    }
    Ok(c)
}

pub const KEEP_POINTS: i64 = 30 * 86400;
const KEEP_DAYS: i64 = 731;

/// In small steps, so that reports are not held up by a long delete.
pub fn prune(c: &Connection, now: i64) -> rusqlite::Result<bool> {
    let old = now - KEEP_POINTS;
    let mut more = false;
    let ids: Vec<i64> = c.prepare("SELECT id FROM series")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut gone = 0;
    for id in ids {
        gone += c.prepare_cached("DELETE FROM point WHERE series_id=?1 AND at<?2")?.execute((id, old))?;
        if gone > 50_000 {
            more = true;
            break;
        }
    }
    c.execute("DELETE FROM day WHERE day<?1", [now / 86400 - KEEP_DAYS])?;
    c.execute("DELETE FROM computer WHERE accepted=0 AND last_seen<?1", [now - 30 * 86400])?;
    c.execute("DELETE FROM session WHERE expires<?1", [now])?;
    c.execute("DELETE FROM token WHERE expires<?1", [now])?;
    c.execute("DELETE FROM event WHERE ended<?1", [now - KEEP_DAYS * 86400])?;
    c.execute("DELETE FROM change WHERE done<?1", [now - KEEP_DAYS * 86400])?;
    c.execute("DELETE FROM outbox WHERE created<?1", [now - 3 * 86400])?;
    Ok(more)
}

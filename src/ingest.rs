//! What computers send. The format is described in PROTOCOL.md.

use crate::app::*;
use crate::{alerts, db};
use rusqlite::{OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Join {
    organization: String,
    name: String,
    #[serde(default)]
    os: String,
    #[serde(default)]
    version: String,
}

pub fn join(app: &App, rq: &Rq) -> Out {
    app.limit(format!("join {}", rq.ip), 30, 3600)?;
    let j: Join = rq.json()?;
    let typed = j.organization.split_whitespace().collect::<Vec<_>>().join(" ");
    let c = app.db();
    let found: Option<(i64, String)> = c.query_row("SELECT id, name FROM organization WHERE name=?1", [cut(&typed, 80)], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((org, organization)) = found else {
        return fail(404, format!("There is no organization called \"{}\" on this server. Please check the spelling.", cut(&typed, 80)));
    };
    let (all, waiting): (i64, i64) = c.query_row("SELECT COUNT(*), COUNT(*) FILTER (WHERE NOT accepted) FROM computer WHERE organization_id=?1", [org], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if waiting >= 50 {
        return fail(429, "Too many computers of this organization are waiting to be accepted. An administrator must accept or remove them first.");
    }
    if all >= app.set.max_computers {
        return fail(403, "This organization has reached the largest number of computers of this server.");
    }
    let key = secret();
    let h = hash(&key);
    let name = Some(cut(&j.name.replace('\n', " "), 80)).filter(|n| !n.is_empty()).unwrap_or("Unnamed computer".into());
    c.execute(
        "INSERT INTO computer(organization_id,key_hash,name,os,version,joined,last_seen,pair) VALUES(?1,?2,?3,?4,?5,?6,?6,?7)",
        (org, &h, name, cut(&j.os, 120), cut(&j.version, 20), app.now(), pair_code(&h)),
    )?;
    Ok(json!({"organization": organization, "key": key, "pair": pair_code(&h)}).into())
}

#[derive(Deserialize)]
#[serde(default)]
struct Report {
    version: String,
    os: String,
    name: String,
    sent_at: i64,
    interval: i64,
    quiet: bool,
    stream: String,
    readings: Vec<Reading>,
    now: Value,
    limits: Value,
    remote_limits: bool,
    applied: Vec<Applied>,
}

impl Default for Report {
    fn default() -> Self {
        Report { version: String::new(), os: String::new(), name: String::new(), sent_at: 0, interval: 300, quiet: false, stream: String::new(), readings: vec![], now: Value::Null, limits: Value::Null, remote_limits: false, applied: vec![] }
    }
}

#[derive(Deserialize)]
struct Reading {
    seq: i64,
    at: i64,
    #[serde(default)]
    verdict: String,
    #[serde(default)]
    down: BTreeMap<String, String>,
    #[serde(default)]
    m: Vec<(String, String, f64)>,
}

#[derive(Deserialize)]
struct Applied {
    id: i64,
    ok: bool,
    #[serde(default)]
    error: String,
}

const KINDS: [&str; 7] = ["cpu", "memory", "disk_health", "disk_temp", "disk_wear", "free_gb", "free_percent"];
const MAX_SERIES: i64 = 300;

fn verdict(v: &str) -> &'static str {
    ["HEALTHY", "WARNING", "CRITICAL"].into_iter().find(|k| *k == v).unwrap_or("UNKNOWN")
}

/// The page trusts the shape of what is stored, so wrong shapes stop here.
fn check_snapshot(s: &Value) -> Result<(), Fail> {
    let list = |k: &str, max: usize| s[k].as_array().is_some_and(|a| a.len() <= max && a.iter().all(Value::is_object));
    if s.is_object() && list("checks", 500) && list("disks", 200) { Ok(()) } else { fail(400, "\"now\" does not have the expected form.") }
}

pub fn report(app: &App, rq: &Rq) -> Out {
    app.limit(format!("report {}", rq.ip), 6000, 600)?;
    let h = hash(&rq.bearer);
    let mut guard = app.db();
    let row = guard
        .query_row("SELECT id, organization_id, stream, seq, blocked, accepted FROM computer WHERE key_hash=?1", [&h], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, bool>(4)?, r.get::<_, bool>(5)?))
        })
        .optional()?;
    let Some((id, org, stream, seq, blocked, accepted)) = row else {
        return fail(401, "The server does not know this computer. It was removed there, or never joined.");
    };
    if blocked {
        return fail(403, "This computer is blocked on the server.");
    }
    app.limit(format!("report of {id}"), 120, 600)?;
    let mut r: Report = rq.json()?;
    let now = app.now();
    let name = cut(&r.name.replace('\n', " "), 80);
    if !accepted {
        guard.execute("UPDATE computer SET last_seen=?2, name=CASE WHEN ?3='' THEN name ELSE ?3 END WHERE id=?1", (id, now, name))?;
        return Ok(json!({"ok": true, "waiting": true, "pair": pair_code(&h)}).into());
    }
    if r.readings.len() > 200 {
        return fail(400, "At most 200 readings in one report.");
    }
    let has_now = !r.now.is_null();
    if has_now {
        check_snapshot(&r.now)?;
    }
    // A wrong clock on the computer must not bend the graphs.
    let off = now - r.sent_at;
    let shift = if r.sent_at > 0 && off.abs() > 120 { off } else { 0 };
    if has_now {
        r.now["at"] = (r.now["at"].as_i64().unwrap_or(now).saturating_add(shift)).min(now).into();
    }

    let t = guard.transaction()?;
    let stream_new = cut(&r.stream, 64);
    let mut last = if stream_new == stream { seq } else { 0 };
    let mut state = None;
    for x in &r.readings {
        if x.seq <= last {
            continue;
        }
        last = x.seq;
        let at = x.at.saturating_add(shift).min(now);
        store(&t, id, at, x, now)?;
        alerts::note(&t, id, &x.down, at)?;
        state = Some(verdict(&x.verdict));
    }
    t.execute(
        "UPDATE computer SET last_seen=?2, stream=?3, seq=?4, name=CASE WHEN ?5='' THEN name ELSE ?5 END, os=?6, version=?7, every=?8, remote_ok=?9, verdict=COALESCE(?10,verdict) WHERE id=?1",
        (id, now, stream_new, last, name, cut(&r.os, 120), cut(&r.version, 20), r.interval.clamp(20, 3600), r.remote_limits, state),
    )?;
    if has_now {
        t.execute("UPDATE computer SET snapshot=?2 WHERE id=?1", (id, r.now.to_string()))?;
        inventory(&t, org, id, &r.now, now)?;
    }
    if r.limits.is_object() {
        t.execute("UPDATE computer SET limits=?2 WHERE id=?1", (id, r.limits.to_string()))?;
    }
    for a in &r.applied {
        t.execute(
            "UPDATE change SET state=?3, error=?4, done=?5 WHERE id=?1 AND computer_id=?2 AND state='waiting'",
            (a.id, id, if a.ok { "done" } else { "refused" }, cut(&a.error, 300), now),
        )?;
    }
    alerts::back(&t, id, now)?;
    if !r.quiet {
        alerts::tell(app, &t, id)?;
    }
    let changes: Vec<Value> = t
        .prepare_cached("SELECT id, item, key, value FROM change WHERE computer_id=?1 AND state='waiting' ORDER BY id LIMIT 100")?
        .query_map([id], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "item": r.get::<_, String>(1)?, "key": r.get::<_, String>(2)?, "value": r.get::<_, String>(3)?})))?
        .collect::<Result<_, _>>()?;
    t.commit()?;
    Ok(json!({"ok": true, "changes": changes}).into())
}

fn store(t: &Transaction, id: i64, at: i64, x: &Reading, now: i64) -> Result<(), Fail> {
    if at < now - db::KEEP_POINTS {
        return Ok(());
    }
    for (kind, item, v) in x.m.iter().take(MAX_SERIES as usize) {
        if !KINDS.contains(&kind.as_str()) || !v.is_finite() || v.abs() > 1e9 {
            continue;
        }
        let item = cut(item, 200);
        let find = || t.prepare_cached("SELECT id FROM series WHERE computer_id=?1 AND kind=?2 AND item=?3")?.query_row((id, kind, &item), |r| r.get::<_, i64>(0)).optional();
        let series = match find()? {
            Some(s) => s,
            None => {
                let n: i64 = t.query_row("SELECT COUNT(*) FROM series WHERE computer_id=?1", [id], |r| r.get(0))?;
                if n >= MAX_SERIES {
                    continue;
                }
                t.execute("INSERT INTO series(computer_id,kind,item) VALUES(?1,?2,?3)", (id, kind, &item))?;
                t.last_insert_rowid()
            }
        };
        if t.prepare_cached("INSERT OR IGNORE INTO point VALUES(?1,?2,?3)")?.execute((series, at, v))? == 1 {
            t.prepare_cached("INSERT INTO day VALUES(?1,?2,?3,?3,?3,1) ON CONFLICT(series_id,day) DO UPDATE SET lo=MIN(lo,excluded.lo), hi=MAX(hi,excluded.hi), total=total+excluded.total, n=n+1")?.execute((series, at.div_euclid(86400), v))?;
        }
    }
    Ok(())
}

/// One row for each disk in each computer it was ever in.
fn inventory(t: &Transaction, org: i64, id: i64, snap: &Value, now: i64) -> Result<(), Fail> {
    let disks = snap["disks"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if disks.is_empty() && snap["checks"].as_array().is_some_and(|c| c.iter().any(|c| c["id"] == "disk_health")) {
        return Ok(()); // the disks could not be read this time; that says nothing about them
    }
    t.execute("UPDATE disk SET present=0 WHERE computer_id=?1", [id])?;
    for d in disks {
        let text = |k: &str| cut(d[k].as_str().unwrap_or(""), 200);
        let item = [text("own_key"), text("serial"), text("device")].into_iter().find(|s| !s.is_empty()).unwrap_or_default();
        t.prepare_cached(
            "INSERT INTO disk(organization_id,computer_id,item,serial,model,kind,size_gb,first_seen,last_seen,present,health,temp,wear,hours,life)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?8,1,?9,?10,?11,?12,?13)
             ON CONFLICT(computer_id,item) DO UPDATE SET model=excluded.model, kind=excluded.kind, size_gb=excluded.size_gb, last_seen=excluded.last_seen, present=1,
             health=excluded.health, temp=excluded.temp, wear=excluded.wear, hours=excluded.hours, life=excluded.life",
        )?
        .execute(rusqlite::params![
            org, id, item, text("serial"), text("model"), text("kind"), d["size_gb"].as_f64(), now,
            d["health_percent"].as_f64(), d["temperature_c"].as_f64(), d["wear_percent"].as_f64(), d["power_on_hours"].as_i64(), d["life_estimate"].as_str().map(|s| cut(s, 200))
        ])?;
    }
    Ok(())
}

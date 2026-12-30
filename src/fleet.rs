//! Computers, history, disks, problems and remote limits, as the page sees them.
//! Every query names the organization: nobody can reach another one's data.

use crate::app::*;
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};

fn mine(c: &Connection, u: &User, id: i64) -> Result<(), Fail> {
    let ok: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM computer WHERE id=?1 AND organization_id=?2)", (id, u.organization), |r| r.get(0))?;
    if ok { Ok(()) } else { fail(404, "This computer does not exist.") }
}

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or_default()
}

/// Enough for a line in the overview, not the whole result.
fn brief(s: &Value) -> Value {
    let worst = |k: &str, low: bool| {
        s["disks"].as_array().into_iter().flatten().filter_map(|d| d[k].as_f64()).reduce(|a, b| if low { a.min(b) } else { a.max(b) })
    };
    let bad: Vec<Value> = s["checks"].as_array().into_iter().flatten().filter(|c| c["status"] == "CRITICAL" || c["status"] == "WARN").take(5).map(|c| json!({"label": c["label"], "value": c["value"], "status": c["status"]})).collect();
    json!({"health": worst("health_percent", true), "temp": worst("temperature_c", false), "disks": s["disks"].as_array().map_or(0, Vec::len), "free_gb": s["free_gb"], "cpu": s["cpu"], "memory": s["memory"], "bad": bad})
}

pub fn list(app: &App, rq: &Rq) -> Out {
    let u = app.user(rq)?;
    let c = app.db();
    let rows: Vec<Value> = c
        .prepare("SELECT id,name,branch,os,version,last_seen,every,verdict,snapshot,blocked,accepted,pair,joined,(SELECT COUNT(*) FROM event e WHERE e.computer_id=computer.id AND e.ended IS NULL) FROM computer WHERE organization_id=?1 ORDER BY branch COLLATE NOCASE, name COLLATE NOCASE")?
        .query_map([u.organization], |r| {
            Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "branch": r.get::<_, String>(2)?, "os": r.get::<_, String>(3)?, "version": r.get::<_, String>(4)?, "last_seen": r.get::<_, i64>(5)?,
                "every": r.get::<_, i64>(6)?, "verdict": r.get::<_, String>(7)?, "brief": brief(&parse(r.get(8)?)), "blocked": r.get::<_, bool>(9)?, "accepted": r.get::<_, bool>(10)?, "pair": r.get::<_, String>(11)?, "joined": r.get::<_, i64>(12)?, "open": r.get::<_, i64>(13)?}))
        })?
        .collect::<Result<_, _>>()?;
    Ok(json!({"now": app.now(), "computers": rows}).into())
}

pub fn one(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.user(rq)?;
    let c = app.db();
    mine(&c, &u, id)?;
    let mut j = c.query_row("SELECT name,branch,os,version,joined,last_seen,every,verdict,snapshot,limits,remote_ok,blocked,accepted FROM computer WHERE id=?1", [id], |r| {
        Ok(json!({"id": id, "name": r.get::<_, String>(0)?, "branch": r.get::<_, String>(1)?, "os": r.get::<_, String>(2)?, "version": r.get::<_, String>(3)?, "joined": r.get::<_, i64>(4)?, "last_seen": r.get::<_, i64>(5)?, "every": r.get::<_, i64>(6)?,
            "verdict": r.get::<_, String>(7)?, "snapshot": parse(r.get(8)?), "limits": parse(r.get(9)?), "remote_ok": r.get::<_, bool>(10)?, "blocked": r.get::<_, bool>(11)?, "accepted": r.get::<_, bool>(12)?}))
    })?;
    let series: Vec<Value> = c.prepare("SELECT id,kind,item FROM series WHERE computer_id=?1 ORDER BY kind,item")?.query_map([id], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "item": r.get::<_, String>(2)?})))?.collect::<Result<_, _>>()?;
    let changes: Vec<Value> = c
        .prepare("SELECT id,who,created,label,value,state,error,done,item,key FROM change WHERE computer_id=?1 ORDER BY id DESC LIMIT 50")?
        .query_map([id], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "who": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "label": r.get::<_, String>(3)?, "value": r.get::<_, String>(4)?, "state": r.get::<_, String>(5)?, "error": r.get::<_, String>(6)?, "done": r.get::<_, Option<i64>>(7)?, "item": r.get::<_, String>(8)?, "key": r.get::<_, String>(9)?})))?
        .collect::<Result<_, _>>()?;
    j["series"] = series.into();
    j["changes"] = changes.into();
    j["events"] = event_rows(&c, "e.computer_id=?1", id, 50)?.into();
    j["now"] = app.now().into();
    Ok(j.into())
}

pub fn accept(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    let c = app.db();
    mine(&c, &u, id)?;
    c.execute("UPDATE computer SET accepted=1, last_seen=?2 WHERE id=?1", (id, app.now()))?;
    Ok(json!({"ok": true}).into())
}

#[derive(Deserialize)]
struct Change {
    branch: Option<String>,
    blocked: Option<bool>,
}

pub fn change(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    let n: Change = rq.json()?;
    let mut db = app.db();
    mine(&db, &u, id)?;
    let c = db.transaction()?;
    if let Some(b) = n.branch {
        c.execute("UPDATE computer SET branch=?2 WHERE id=?1", (id, cut(&b.replace('\n', " "), 80)))?;
    }
    if let Some(b) = n.blocked {
        c.execute("UPDATE computer SET blocked=?2, last_seen=?3 WHERE id=?1", (id, b, app.now()))?;
        // Nothing arrives any more, so open problems would stay open for ever.
        c.execute("UPDATE event SET ended=?2, told_end=1 WHERE computer_id=?1 AND ended IS NULL AND ?3", (id, app.now(), b))?;
    }
    c.commit()?;
    Ok(json!({"ok": true}).into())
}

pub fn remove(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    let c = app.db();
    mine(&c, &u, id)?;
    c.execute("DELETE FROM computer WHERE id=?1", [id])?;
    Ok(json!({"ok": true}).into())
}

/// Points for a graph: [time, average, lowest, highest].
pub fn history(app: &App, rq: &Rq, series: i64) -> Out {
    let u = app.user(rq)?;
    let days: i64 = rq.param("days").and_then(|d| d.parse().ok()).unwrap_or(7).clamp(1, 731);
    let c = app.db();
    let ok: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM series s JOIN computer k ON k.id=s.computer_id WHERE s.id=?1 AND k.organization_id=?2)", (series, u.organization), |r| r.get(0))?;
    if !ok {
        return fail(404, "Not found.");
    }
    let now = app.now();
    let row = |r: &rusqlite::Row| Ok(json!([r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, f64>(3)?]));
    let points: Vec<Value> = if days <= 30 {
        let step = (days * 86400 / 400).max(60);
        c.prepare("SELECT MIN(at), AVG(v), MIN(v), MAX(v) FROM point WHERE series_id=?1 AND at>?2 GROUP BY at/?3 ORDER BY 1")?.query_map((series, now - days * 86400, step), row)?.collect::<Result<_, _>>()?
    } else {
        c.prepare("SELECT day*86400+43200, total/n, lo, hi FROM day WHERE series_id=?1 AND day>?2 ORDER BY day")?.query_map((series, now / 86400 - days), row)?.collect::<Result<_, _>>()?
    };
    Ok(json!({"from": now - days * 86400, "to": now, "points": points}).into())
}

pub fn disks(app: &App, rq: &Rq) -> Out {
    let u = app.user(rq)?;
    let c = app.db();
    let rows: Vec<Value> = c
        .prepare("SELECT d.computer_id,k.name,k.branch,d.serial,d.model,d.kind,d.size_gb,d.first_seen,d.last_seen,d.present,d.health,d.temp,d.wear,d.hours,d.life,d.item FROM disk d JOIN computer k ON k.id=d.computer_id WHERE d.organization_id=?1 ORDER BY d.present DESC, d.health IS NULL, d.health, d.model")?
        .query_map([u.organization], |r| {
            Ok(json!({"computer": r.get::<_, i64>(0)?, "computer_name": r.get::<_, String>(1)?, "branch": r.get::<_, String>(2)?, "serial": r.get::<_, String>(3)?, "model": r.get::<_, String>(4)?, "kind": r.get::<_, String>(5)?, "size_gb": r.get::<_, Option<f64>>(6)?,
                "first_seen": r.get::<_, i64>(7)?, "last_seen": r.get::<_, i64>(8)?, "present": r.get::<_, bool>(9)?, "health": r.get::<_, Option<f64>>(10)?, "temp": r.get::<_, Option<f64>>(11)?, "wear": r.get::<_, Option<f64>>(12)?, "hours": r.get::<_, Option<i64>>(13)?, "life": r.get::<_, Option<String>>(14)?, "item": r.get::<_, String>(15)?}))
        })?
        .collect::<Result<_, _>>()?;
    Ok(json!({"disks": rows, "now": app.now()}).into())
}

fn event_rows(c: &Connection, which: &str, id: i64, max: i64) -> Result<Vec<Value>, Fail> {
    let sql = format!("SELECT e.computer_id,k.name,k.branch,e.item,e.text,e.started,e.ended FROM event e JOIN computer k ON k.id=e.computer_id WHERE {which} ORDER BY e.ended IS NOT NULL, e.started DESC LIMIT ?2");
    let rows = c.prepare(&sql)?.query_map((id, max), |r| {
        Ok(json!({"computer": r.get::<_, i64>(0)?, "computer_name": r.get::<_, String>(1)?, "branch": r.get::<_, String>(2)?, "item": r.get::<_, String>(3)?, "text": r.get::<_, String>(4)?, "started": r.get::<_, i64>(5)?, "ended": r.get::<_, Option<i64>>(6)?}))
    })?
    .collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn events(app: &App, rq: &Rq) -> Out {
    let u = app.user(rq)?;
    let c = app.db();
    Ok(json!({"now": app.now(), "events": event_rows(&c, "k.organization_id=?1", u.organization, 300)?}).into())
}

#[derive(Deserialize)]
struct Limits {
    changes: Vec<LimitChange>,
}

#[derive(Deserialize)]
struct LimitChange {
    item: String,
    key: String,
    value: String,
}

/// Only what the computer itself listed can be changed, and it checks again.
fn label_of(limits: &Value, x: &LimitChange) -> Option<String> {
    let find = |k: &str, id: &str, v: &str| limits[k].as_array()?.iter().find(|e| e[id] == v);
    if x.item.is_empty() {
        return Some(find("shared", "path", &x.key)?["label"].as_str()?.to_string());
    }
    let c = find("components", "id", &x.item)?;
    let what = match x.key.as_str() {
        "check" => "Check it".to_string(),
        "only_warn" => "Only warn, never alert".to_string(),
        k => {
            let n = c["numbers"].as_array()?.iter().find(|n| n["key"] == k)?;
            format!("{} ({})", n["label"].as_str()?, n["unit"].as_str()?)
        }
    };
    Some(format!("{} \u{2013} {what}", c["title"].as_str()?))
}

pub fn set_limits(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    let n: Limits = rq.json()?;
    let mut db = app.db();
    mine(&db, &u, id)?;
    let c = db.transaction()?;
    let (limits, ok, waiting): (String, bool, i64) = c.query_row("SELECT limits, remote_ok, (SELECT COUNT(*) FROM change WHERE computer_id=computer.id AND state='waiting') FROM computer WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    if !ok {
        return fail(403, "This computer does not accept changes from the server. That is decided on the computer itself.");
    }
    if n.changes.is_empty() || n.changes.len() as i64 + waiting > 100 {
        return fail(400, "Please change between 1 and 100 values at a time.");
    }
    let limits = parse(limits);
    for x in &n.changes {
        let Some(label) = label_of(&limits, x) else { return fail(400, "This computer does not have such a limit.") };
        let v = x.value.trim();
        let word = matches!(v, "yes" | "no");
        if !(v.is_empty() && !x.item.is_empty() || word || v.parse::<f64>().is_ok_and(|n| n.is_finite() && n >= 0.0)) {
            return fail(400, format!("{label}: please enter a number."));
        }
        // A newer wish replaces one that has not been fetched yet.
        c.execute("UPDATE change SET state='replaced', done=?4 WHERE computer_id=?1 AND item=?2 AND key=?3 AND state='waiting'", (id, &x.item, &x.key, app.now()))?;
        c.execute("INSERT INTO change(computer_id,who,created,item,key,label,value) VALUES(?1,?2,?3,?4,?5,?6,?7)", (id, format!("{} ({})", u.name, u.email), app.now(), &x.item, &x.key, cut(&label, 300), v))?;
    }
    c.commit()?;
    Ok(json!({"ok": true}).into())
}

pub fn cancel(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    let c = app.db();
    let computer: Option<i64> = c.query_row("SELECT computer_id FROM change WHERE id=?1 AND state='waiting'", [id], |r| r.get(0)).optional()?;
    let Some(computer) = computer else { return fail(404, "This change was already carried out.") };
    mine(&c, &u, computer)?;
    c.execute("UPDATE change SET state='cancelled', done=?2 WHERE id=?1", (id, app.now()))?;
    Ok(json!({"ok": true}).into())
}

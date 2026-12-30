//! Whole stories through the same door as real requests.

use crate::app::*;
use crate::{alerts, db, owner};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

struct Person<'a>(&'a App, String);

fn server() -> App {
    let set = Settings { public_url: "https://h.example".into(), trust_proxy: false, max_computers: 5, telegram_token: String::new(), telegram_api: String::new(), private_webhooks: false };
    App::new(set, db::open(":memory:").unwrap())
}

fn call(a: &App, post: bool, path: &str, cookie: &str, bearer: &str, body: Value) -> Out {
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    // Another address each time, so that the limits do not get in the way.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    a.handle(&Rq { post, path: format!("/api/{p}"), query: q.into(), cookie: cookie.into(), bearer: bearer.into(), ours: true, ip: N.fetch_add(1, Ordering::Relaxed).to_string(), body: body.to_string().into_bytes() })
}

impl Person<'_> {
    fn get(&self, p: &str) -> Value {
        call(self.0, false, p, &self.1, "", Value::Null).unwrap().json
    }
    fn post(&self, p: &str, b: Value) -> Result<Value, u16> {
        call(self.0, true, p, &self.1, "", b).map(|r| r.json).map_err(|e| e.0)
    }
    fn code(&self, p: &str) -> u16 {
        call(self.0, false, p, &self.1, "", Value::Null).map_or_else(|e| e.0, |_| 200)
    }
}

fn enter(a: &App, r: Out) -> Person<'_> {
    Person(a, r.unwrap().cookie.unwrap().split(';').next().unwrap().to_string())
}

fn token_in(text: &str) -> String {
    let i = text.find("/#/").unwrap() + 3;
    text[i..].split('/').nth(1).unwrap().split_whitespace().next().unwrap().to_string()
}

fn last_mail(a: &App) -> (String, String) {
    a.db().query_row("SELECT target, subject||char(10)||body FROM outbox WHERE channel='mail' ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
}

fn boss(a: &App) -> Person<'_> {
    let link = owner::setup_link(a).unwrap().unwrap();
    let b = enter(a, call(a, true, "setup", "", "", json!({"token": token_in(&link), "name": "Boss", "email": "boss@example.com", "password": "a long password"})));
    b.post("super/signup", json!({"on": true})).unwrap();
    b.post("super/email", json!({"host": "mail.example.com", "port": 587, "security": "starttls", "user": "u", "password": "mail secret", "from": "SBHA <a@example.com>"})).unwrap();
    b
}

fn org<'a>(a: &'a App, name: &str, email: &str) -> Person<'a> {
    call(a, true, "register", "", "", json!({"organization": name, "name": "Ann", "email": email, "password": "a long password"})).unwrap();
    enter(a, call(a, true, "confirm", "", "", json!({"token": token_in(&last_mail(a).1)})))
}

fn join(a: &App, org: &str, name: &str) -> String {
    call(a, true, "v1/join", "", "", json!({"organization": org, "name": name, "os": "Windows 11", "version": "0.2.0"})).unwrap().json["key"].as_str().unwrap().into()
}

fn report(a: &App, key: &str, seq: i64, down: Value, more: Value) -> Result<Value, u16> {
    let t = a.now();
    let disk = json!({"index": 0, "serial": "S1", "model": "Disk A", "kind": "SSD", "size_gb": 512.0, "health_percent": 69.0, "temperature_c": 41.0, "power_on_hours": 100, "device": "/dev/sda"});
    let mut b = json!({"v": 1, "version": "0.2.0", "os": "Windows 11", "name": "PC 1", "sent_at": t, "interval": 300, "stream": "s", "remote_limits": true,
        "readings": [{"seq": seq, "at": t, "verdict": if down.as_object().unwrap().is_empty() {"HEALTHY"} else {"CRITICAL"}, "down": down, "m": [["cpu", "", 12.5], ["disk_health", "S1", 69.0], ["nonsense", "", 1.0]]}],
        "now": {"at": t, "verdict": "HEALTHY", "checks": [{"id": "cpu", "label": "CPU", "status": "OK", "value": "12%"}], "disks": [disk]},
        "limits": {"shared": [{"path": "cpu.warn_percent", "label": "Warn at CPU (%)"}], "components": [{"id": "disk:S1", "title": "Disk0", "numbers": [{"key": "warn", "label": "Warn below", "unit": "%"}]}]}});
    for (k, v) in more.as_object().into_iter().flatten() {
        b[k] = v.clone();
    }
    call(a, true, "v1/report", "", key, b).map(|r| r.json).map_err(|e| e.0)
}

#[test]
fn signup_only_when_the_super_admin_allows_it() {
    let a = server();
    let form = |n: &str, e: &str| json!({"organization": n, "name": "Ann", "email": e, "password": "a long password"});
    let reg = |f: Value| call(&a, true, "register", "", "", f).map(|_| ()).map_err(|e| e.0);
    assert_eq!(reg(form("Acme", "ann@example.com")), Err(403));
    let b = boss(&a);
    assert!(owner::setup_link(&a).unwrap().is_none(), "only one super admin");
    let ann = org(&a, "Acme", "ann@example.com");
    assert_eq!(ann.get("me")["organization"], "Acme");
    assert_eq!(reg(form("ACME", "x@example.com")), Err(400), "the name is taken");
    assert_eq!(reg(form("Other", "ANN@example.com")), Ok(()), "does not say that the address is known");
    assert!(last_mail(&a).1.contains("already have"));
    assert!(reg(json!({"organization": "Weak", "name": "Ann", "email": "w@example.com", "password": "short"})).is_err());
    b.post("super/signup", json!({"on": false})).unwrap();
    assert_eq!(reg(form("Later", "l@example.com")), Err(403));
}

#[test]
fn the_super_admin_sees_numbers_only_and_no_mail_password() {
    let a = server();
    let b = boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    let k = join(&a, "acme", "Secret name");
    let id = ann.get("computers")["computers"][0]["id"].as_i64().unwrap();
    ann.post(&format!("computers/{id}/accept"), json!({})).unwrap();
    report(&a, &k, 1, json!({"disk:S1": "health 9%"}), json!({})).unwrap();
    join(&a, "Acme", "Two");
    let o = b.get("super");
    let row = &o["organizations"][0];
    assert_eq!((row["computers"].as_i64(), row["waiting"].as_i64(), row["disks"].as_i64(), row["problems"].as_i64(), row["users"].as_i64()), (Some(1), Some(1), Some(1), Some(1), Some(1)));
    for hidden in ["mail secret", "S1", "PC 1", "Two", "ann@"] {
        assert!(!o.to_string().contains(hidden), "{hidden}");
    }
    for p in ["computers", "disks", "events", "organization", &format!("computers/{id}")] {
        assert_eq!(b.code(p), 403, "{p}");
    }
    assert_eq!(ann.code("super"), 403);
    // The saved mail password must not go to another server.
    let set = |host: &str| b.post("super/email", json!({"host": host, "port": 587, "security": "starttls", "user": "u", "password": "", "from": "a@example.com"}));
    assert!(set("evil.example").is_err() && set("mail.example.com").is_ok());
    assert_eq!(alerts::smtp(&a, &a.db()).unwrap().password, "mail secret");
}

#[test]
fn a_computer_counts_only_after_it_was_accepted() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    assert_eq!(call(&a, true, "v1/join", "", "", json!({"organization": "Acne", "name": "x"})).unwrap_err().0, 404);
    let k = join(&a, "  acme ", "PC");
    let r = report(&a, &k, 1, json!({"cpu": "CPU 99%"}), json!({})).unwrap();
    assert!(r["waiting"] == true && r["changes"].is_null());
    let c = &ann.get("computers")["computers"][0];
    assert!(c["accepted"] == false && c["pair"] == r["pair"] && c["brief"]["disks"] == 0);
    assert!(ann.get("disks")["disks"].as_array().unwrap().is_empty() && ann.get("events")["events"].as_array().unwrap().is_empty());
    let id = c["id"].as_i64().unwrap();
    ann.post(&format!("computers/{id}/accept"), json!({})).unwrap();
    // The same reading again, because the client kept it.
    assert!(report(&a, &k, 1, json!({}), json!({})).unwrap()["changes"].is_array());
    let c = &ann.get("computers")["computers"][0];
    assert!(c["verdict"] == "HEALTHY" && c["brief"]["health"] == 69.0);
    ann.post(&format!("computers/{id}"), json!({"blocked": true})).unwrap();
    assert_eq!(report(&a, &k, 2, json!({}), json!({})), Err(403));
    ann.post(&format!("computers/{id}/remove"), json!({})).unwrap();
    assert_eq!(report(&a, &k, 3, json!({}), json!({})), Err(401));
    assert_eq!(report(&a, "", 3, json!({}), json!({})), Err(401));
}

#[test]
fn organizations_never_see_each_other() {
    let a = server();
    boss(&a);
    let (ann, bob) = (org(&a, "Acme", "ann@example.com"), org(&a, "Bobs", "bob@example.com"));
    let k = join(&a, "Acme", "PC");
    let id = ann.get("computers")["computers"][0]["id"].as_i64().unwrap();
    assert_eq!(bob.post(&format!("computers/{id}/accept"), json!({})), Err(404));
    ann.post(&format!("computers/{id}/accept"), json!({})).unwrap();
    report(&a, &k, 1, json!({"cpu": "CPU 99%"}), json!({})).unwrap();
    let one = ann.get(&format!("computers/{id}"));
    let series = one["series"][0]["id"].as_i64().unwrap();
    assert_eq!(ann.code(&format!("history/{series}?days=2")), 200);
    for p in [format!("computers/{id}"), format!("history/{series}?days=2")] {
        assert_eq!(bob.code(&p), 404, "{p}");
    }
    let change = json!({"changes": [{"item": "", "key": "cpu.warn_percent", "value": "5"}]});
    for (p, b) in [("", json!({"blocked": true})), ("/remove", json!({})), ("/limits", change.clone())] {
        assert_eq!(bob.post(&format!("computers/{id}{p}"), b), Err(404), "{p}");
    }
    ann.post(&format!("computers/{id}/limits"), change).unwrap();
    let ch = ann.get(&format!("computers/{id}"))["changes"][0]["id"].as_i64().unwrap();
    assert_eq!(bob.post(&format!("changes/{ch}/cancel"), json!({})), Err(404));
    let ann_id = ann.get("me")["id"].as_i64().unwrap();
    assert_eq!(bob.post(&format!("users/{ann_id}"), json!({"remove": true})), Err(404));
    for p in ["computers", "disks", "events"] {
        let t = bob.get(p).to_string();
        assert!(!t.contains("PC") && !t.contains("S1"), "{p}: {t}");
    }
    // Nothing without signing in, and nothing from another web site.
    let nobody = Person(&a, String::new());
    for p in ["me", "organization", "computers", "disks", "events", "super"] {
        assert_eq!(nobody.code(p), 401, "{p}");
    }
    let foreign = Rq { post: true, path: "/api/logout".into(), cookie: ann.1.clone(), ..Default::default() };
    assert_eq!(a.handle(&foreign).unwrap_err().0, 403);
}

#[test]
fn people_who_may_only_look_cannot_change_anything() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    ann.post("organization", json!({"name": "Acme", "silence_hours": 72, "webhook_url": "https://hook.example/x"})).unwrap();
    ann.post("invite", json!({"email": "carl@example.com", "admin": false})).unwrap();
    let (to, text) = last_mail(&a);
    assert_eq!(to, "carl@example.com");
    let t = token_in(&text);
    let acc = json!({"token": t, "name": "Carl", "password": "another password"});
    let carl = enter(&a, call(&a, true, "accept", "", "", acc.clone()));
    assert!(call(&a, true, "accept", "", "", acc).is_err(), "works once");
    join(&a, "Acme", "PC");
    let id = carl.get("computers")["computers"][0]["id"].as_i64().unwrap();
    for (p, b) in [("invite".to_string(), json!({"email": "x@example.com"})), (format!("computers/{id}/accept"), json!({})), (format!("computers/{id}/remove"), json!({})), ("organization".into(), json!({"name": "Mine", "silence_hours": 1, "webhook_url": ""})), ("test-alert".into(), json!({}))] {
        assert_eq!(carl.post(&p, b), Err(403), "{p}");
    }
    let o = carl.get("organization");
    assert!(o["webhook_url"].is_null() && o["webhook_secret"].is_null() && o["name"] == "Acme");
    // Removed people are out at once.
    let n = carl.get("me")["id"].as_i64().unwrap();
    ann.post(&format!("users/{n}"), json!({"remove": true})).unwrap();
    assert_eq!(carl.code("me"), 401);
}

#[test]
fn readings_are_counted_once_and_a_wrong_clock_is_corrected() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    let k = join(&a, "Acme", "PC");
    let id = ann.get("computers")["computers"][0]["id"].as_i64().unwrap();
    ann.post(&format!("computers/{id}/accept"), json!({})).unwrap();
    let t = a.now();
    let wrong = t - 40 * 86400; // the clock of the computer is 40 days late
    let r = |from: i64, n: i64| json!((0..n).map(|i| json!({"seq": from + i, "at": wrong - 300 * (n - 1 - i), "verdict": "HEALTHY", "m": [["cpu", "", 10.0 + i as f64]]})).collect::<Vec<_>>());
    for _ in 0..2 {
        report(&a, &k, 0, json!({}), json!({"sent_at": wrong, "readings": r(1, 10)})).unwrap();
    }
    let s = ann.get(&format!("computers/{id}"))["series"].as_array().unwrap().iter().find(|s| s["kind"] == "cpu").unwrap()["id"].as_i64().unwrap();
    let points = ann.get(&format!("history/{s}?days=1"))["points"].as_array().unwrap().clone();
    assert_eq!(points.len(), 10);
    assert!((points[9][0].as_i64().unwrap() - t).abs() < 5 && points[9][1] == 19.0);
    let day = ann.get(&format!("history/{s}?days=90"))["points"].clone();
    assert_eq!(day.as_array().unwrap().iter().map(|d| d[3].as_f64().unwrap()).fold(0.0, f64::max), 19.0);
    // Numbering starts again after the client lost its state.
    report(&a, &k, 1, json!({"x": "bad"}), json!({"stream": "new"})).unwrap();
    assert_eq!(ann.get("events")["events"].as_array().unwrap().len(), 1);
    assert!(report(&a, &k, 9, json!({}), json!({"now": {"checks": 5}})).is_err());
}

#[test]
fn alerts_are_sent_once_and_silence_is_noticed() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    let k = join(&a, "Acme", "PC");
    let id = ann.get("computers")["computers"][0]["id"].as_i64().unwrap();
    ann.post(&format!("computers/{id}/accept"), json!({})).unwrap();
    let subjects = || -> Vec<String> { a.db().prepare("SELECT subject FROM outbox WHERE subject LIKE '%PC 1%' ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect() };
    let bad = json!({"disk:S1": "Hard disk health: Disk0 9%"});
    report(&a, &k, 1, bad.clone(), json!({"quiet": true})).unwrap();
    assert!(subjects().is_empty(), "held back outside active hours");
    report(&a, &k, 2, bad.clone(), json!({})).unwrap();
    report(&a, &k, 3, bad, json!({})).unwrap();
    assert_eq!(subjects(), ["PROBLEM: PC 1: Hard disk health: Disk0 9%"]);
    report(&a, &k, 4, json!({}), json!({})).unwrap();
    report(&a, &k, 5, json!({}), json!({})).unwrap();
    assert_eq!(subjects()[1..], ["OK again: PC 1"]);
    // Failed and recovered while there was no internet: in the list, no alarm.
    let t = a.now();
    report(&a, &k, 0, json!({}), json!({"readings": [{"seq": 6, "at": t - 600, "down": {"cpu": "CPU"}}, {"seq": 7, "at": t, "down": {}}]})).unwrap();
    assert_eq!(subjects().len(), 2);
    assert_eq!(ann.get("events")["events"].as_array().unwrap().len(), 2);

    let hours = |h: i64| { a.shift.fetch_add(h * 3600, Ordering::Relaxed); };
    alerts::silence(&a).unwrap();
    for _ in 0..71 * 5 {
        a.shift.fetch_add(720, Ordering::Relaxed);
        alerts::silence(&a).unwrap();
    }
    assert_eq!(subjects().len(), 2, "71 hours are not enough");
    for _ in 0..10 {
        a.shift.fetch_add(720, Ordering::Relaxed);
        alerts::silence(&a).unwrap();
    }
    assert_eq!(subjects()[2..], ["PROBLEM: PC 1: No report for more than 72 hours"]);
    report(&a, &k, 8, json!({}), json!({})).unwrap();
    assert_eq!(subjects().len(), 4);
    // The server itself was off for a week: nobody is to blame.
    hours(7 * 24);
    alerts::silence(&a).unwrap();
    assert_eq!(subjects().len(), 4);
}

#[test]
fn limits_reach_the_computer_and_its_answer_comes_back() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    let k = join(&a, "Acme", "PC");
    let id = ann.get("computers")["computers"][0]["id"].as_i64().unwrap();
    ann.post(&format!("computers/{id}/accept"), json!({})).unwrap();
    let set = |item: &str, key: &str, value: &str| ann.post(&format!("computers/{id}/limits"), json!({"changes": [{"item": item, "key": key, "value": value}]}));
    assert_eq!(set("", "cpu.warn_percent", "70"), Err(403), "not before the computer allowed it");
    report(&a, &k, 1, json!({}), json!({})).unwrap();
    for (i, key, v) in [("", "ui.password", "x"), ("", "disk_health.smartctl_path", "5"), ("disk:S9", "warn", "5"), ("disk:S1", "warn_gb", "5"), ("disk:S1", "warn", "abc"), ("", "cpu.warn_percent", "")] {
        assert_eq!(set(i, key, v), Err(400), "{key}={v}");
    }
    set("", "cpu.warn_percent", "60").unwrap();
    set("", "cpu.warn_percent", "70").unwrap();
    set("disk:S1", "warn", "40").unwrap();
    let c = report(&a, &k, 2, json!({}), json!({})).unwrap()["changes"].clone();
    assert_eq!((c.as_array().unwrap().len(), c[0]["value"].as_str(), c[1]["item"].as_str()), (2, Some("70"), Some("disk:S1")));
    let done = json!({"applied": [{"id": c[0]["id"], "ok": true}, {"id": c[1]["id"], "ok": false, "error": "no"}]});
    assert_eq!(report(&a, &k, 3, json!({}), done).unwrap()["changes"], json!([]));
    let one = ann.get(&format!("computers/{id}"));
    let states: Vec<&str> = one["changes"].as_array().unwrap().iter().map(|c| c["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["refused", "done", "replaced"]);
    report(&a, &k, 4, json!({}), json!({"remote_limits": false})).unwrap();
    assert_eq!(set("", "cpu.warn_percent", "50"), Err(403));
}

#[test]
fn a_moved_disk_is_shown_in_both_places() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    let keys = [join(&a, "Acme", "A"), join(&a, "Acme", "B")];
    for c in ann.get("computers")["computers"].as_array().unwrap() {
        ann.post(&format!("computers/{}/accept", c["id"]), json!({})).unwrap();
    }
    report(&a, &keys[0], 1, json!({}), json!({})).unwrap();
    report(&a, &keys[0], 2, json!({}), json!({"now": {"checks": [{"id": "disk_health"}], "disks": []}})).unwrap();
    assert_eq!(ann.get("disks")["disks"][0]["present"], true, "unreadable is not gone");
    report(&a, &keys[0], 3, json!({}), json!({"now": {"checks": [], "disks": []}})).unwrap();
    report(&a, &keys[1], 1, json!({}), json!({})).unwrap();
    let d = ann.get("disks")["disks"].clone();
    assert_eq!(d.as_array().unwrap().iter().map(|d| d["present"] == true).collect::<Vec<_>>(), [true, false]);
}

#[test]
fn passwords_and_sessions() {
    let a = server();
    boss(&a);
    let ann = org(&a, "Acme", "ann@example.com");
    let login = |p: &str, ip: &str| a.handle(&Rq { post: true, ours: true, path: "/api/login".into(), ip: ip.into(), body: json!({"email": " Ann@Example.com", "password": p}).to_string().into_bytes(), ..Default::default() });
    let r = login("a long password", "1").unwrap().cookie.unwrap();
    assert!(r.contains("HttpOnly") && r.contains("Secure") && r.contains("SameSite=Strict"));
    assert_eq!(login("wrong password", "1").unwrap_err().0, 403);
    call(&a, true, "forgot", "", "", json!({"email": "nobody@example.com"})).unwrap();
    call(&a, true, "forgot", "", "", json!({"email": "ann@example.com"})).unwrap();
    let t = token_in(&last_mail(&a).1);
    let new = enter(&a, call(&a, true, "reset", "", "", json!({"token": t, "password": "brand new password"})));
    assert!(ann.code("me") == 401 && new.code("me") == 200, "old sessions end");
    assert!(login("a long password", "1").is_err());
    for _ in 0..10 {
        let _ = login("guess guess", "2");
    }
    assert_eq!(login("brand new password", "2").unwrap_err().0, 429);
    a.shift.fetch_add(SESSION + 1, Ordering::Relaxed);
    assert_eq!(new.code("me"), 401);
    assert!(!a.db().query_row("SELECT group_concat(hash) FROM session", [], |r| r.get::<_, String>(0)).unwrap().contains(new.1.split('=').nth(1).unwrap()), "only hashes are stored");
}

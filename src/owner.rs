//! The super admin: signup, email settings, and how much is stored for whom.
//! Only numbers about organizations, never what their computers report.

use crate::accounts::{email, hash_password, put_token, sign_in, take_token, title};
use crate::alerts::{self, Smtp};
use crate::app::*;
use serde::Deserialize;
use serde_json::{json, Value};

pub fn signup(app: &App) -> Result<bool, Fail> {
    Ok(app.meta(&app.db(), "signup")? == "yes")
}

/// Printed to the server log until somebody has used it.
pub fn setup_link(app: &App) -> Result<Option<String>, Fail> {
    let c = app.db();
    if c.query_row("SELECT EXISTS(SELECT 1 FROM user WHERE organization_id IS NULL)", [], |r| r.get(0))? {
        return Ok(None);
    }
    c.execute("DELETE FROM token WHERE kind='setup'", [])?;
    let t = put_token(&c, "setup", Value::Null, app.now() + 7 * 86400)?;
    Ok(Some(format!("{}/#/setup/{t}", app.set.public_url)))
}

#[derive(Deserialize)]
struct Setup {
    token: String,
    name: String,
    email: String,
    password: String,
}

pub fn setup(app: &App, rq: &Rq) -> Out {
    app.limit(format!("token {}", rq.ip), 30, 900)?;
    let s: Setup = rq.json()?;
    let (name, mail, pass) = (title(&s.name, "your name")?, email(&s.email)?, hash_password(&s.password)?);
    let mut db = app.db();
    let c = db.transaction()?;
    take_token(&c, "setup", &s.token, app.now())?;
    if c.query_row("SELECT EXISTS(SELECT 1 FROM user WHERE organization_id IS NULL OR email=?1)", [&mail], |r| r.get(0))? {
        return fail(400, "There is already a super admin, or this address is in use.");
    }
    c.execute("INSERT INTO user(email,name,pass,admin,email_alerts,created) VALUES(?1,?2,?3,0,0,?4)", (mail, name, pass, app.now()))?;
    let r = sign_in(app, &c, c.last_insert_rowid())?;
    c.commit()?;
    Ok(r)
}

pub fn overview(app: &App, rq: &Rq) -> Out {
    app.super_admin(rq)?;
    let c = app.db();
    let now = app.now();
    let sql = "SELECT o.name, o.created,
        (SELECT COUNT(*) FROM user u WHERE u.organization_id=o.id),
        COUNT(k.id) FILTER (WHERE k.accepted), COUNT(k.id) FILTER (WHERE NOT k.accepted),
        COUNT(k.id) FILTER (WHERE k.accepted AND k.last_seen>?1-3*k.every-60),
        COUNT(k.id) FILTER (WHERE k.accepted AND EXISTS(SELECT 1 FROM event e WHERE e.computer_id=k.id AND e.ended IS NULL)),
        (SELECT COUNT(*) FROM disk d WHERE d.organization_id=o.id AND d.present), MAX(k.last_seen) FILTER (WHERE k.accepted)
        FROM organization o LEFT JOIN computer k ON k.organization_id=o.id GROUP BY o.id ORDER BY o.name COLLATE NOCASE";
    let rows: Vec<Value> = c
        .prepare(sql)?
        .query_map([now], |r| {
            let n = |i| r.get::<_, i64>(i);
            Ok(json!({"name": r.get::<_, String>(0)?, "created": n(1)?, "users": n(2)?, "computers": n(3)?, "waiting": n(4)?, "online": n(5)?, "problems": n(6)?, "disks": n(7)?, "last_report": r.get::<_, Option<i64>>(8)?}))
        })?
        .collect::<Result<_, _>>()?;
    let size: i64 = c.query_row("SELECT page_count*page_size FROM pragma_page_count(), pragma_page_size()", [], |r| r.get(0))?;
    let undelivered: i64 = c.query_row("SELECT COUNT(*) FROM outbox WHERE attempts>0", [], |r| r.get(0))?;
    let problem: Option<String> = rusqlite::OptionalExtension::optional(c.query_row("SELECT error FROM outbox WHERE channel='mail' AND error<>'' ORDER BY id DESC LIMIT 1", [], |r| r.get(0)))?;
    let m = alerts::smtp(app, &c)?;
    Ok(json!({
        "signup": app.meta(&c, "signup")? == "yes", "organizations": rows, "database_bytes": size, "undelivered": undelivered, "mail_problem": problem,
        "email": {"host": m.host, "port": m.port, "security": m.security, "user": m.user, "has_password": !m.password.is_empty(), "from": m.from},
    })
    .into())
}

#[derive(Deserialize)]
struct On {
    on: bool,
}

pub fn set_signup(app: &App, rq: &Rq) -> Out {
    app.super_admin(rq)?;
    let on = rq.json::<On>()?.on;
    app.set_meta(&app.db(), "signup", if on { "yes" } else { "no" })?;
    Ok(json!({"ok": true}).into())
}

/// An empty password keeps the saved one, but only for the same mail server:
/// otherwise it could be sent to a different one.
pub fn set_email(app: &App, rq: &Rq) -> Out {
    app.super_admin(rq)?;
    let mut n: Smtp = rq.json()?;
    for t in [&mut n.host, &mut n.user, &mut n.from] {
        *t = t.trim().to_string();
    }
    let c = app.db();
    if n.host.is_empty() {
        app.set_meta(&c, "smtp", "")?;
        return Ok(json!({"ok": true}).into());
    }
    let old = alerts::smtp(app, &c)?;
    if n.password.is_empty() && !n.user.is_empty() && !old.password.is_empty() {
        if (&old.host, old.port, &old.user, &old.security) != (&n.host, n.port, &n.user, &n.security) {
            return fail(400, "Please enter the mail password again, because the mail server or user changed.");
        }
        n.password = old.password;
    }
    alerts::transport(&n).map_err(|e| Fail(400, e))?;
    app.set_meta(&c, "smtp", &serde_json::to_string(&n).expect("plain values"))?;
    Ok(json!({"ok": true}).into())
}

/// Sent straight away, so that the page can show what went wrong.
pub fn test_email(app: &App, rq: &Rq) -> Out {
    let u = app.super_admin(rq)?;
    app.limit("test-email".into(), 20, 3600)?;
    let m = alerts::smtp(app, &app.db())?;
    if m.host.is_empty() {
        return fail(400, "Please save the email settings first.");
    }
    alerts::send_mail(&m, &u.email, "SBHA test message", "The email settings of your SBHA server work.\n").map_err(|e| Fail(400, format!("The message was not sent: {e}")))?;
    Ok(json!({"ok": true, "to": u.email}).into())
}

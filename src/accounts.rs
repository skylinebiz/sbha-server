//! Organizations, people, passwords and sessions.

use crate::alerts::{mail, mail_ready};
use crate::app::*;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn hash_password(p: &str) -> Result<String, Fail> {
    if p.chars().count() < 10 || p.len() > 200 {
        return fail(400, "The password needs at least 10 characters.");
    }
    let mut salt = [0u8; 16];
    getrandom::getrandom(&mut salt).expect("the system has random numbers");
    let salt = SaltString::encode_b64(&salt).expect("16 bytes are a valid salt");
    Ok(Argon2::default().hash_password(p.as_bytes(), &salt).map_err(|e| Fail(500, e.to_string()))?.to_string())
}

/// Always calculates, so that the time does not tell whether the address exists.
fn right(p: &str, stored: Option<&str>) -> bool {
    const NOBODY: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let ok = PasswordHash::new(stored.unwrap_or(NOBODY)).is_ok_and(|h| Argon2::default().verify_password(p.as_bytes(), &h).is_ok());
    ok && stored.is_some()
}

pub fn email(text: &str) -> Result<String, Fail> {
    let e = text.trim().to_lowercase();
    let good = e.len() <= 200 && e.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.')) && e.parse::<lettre::Address>().is_ok();
    if good { Ok(e) } else { fail(400, "This is not a complete email address.") }
}

pub fn title(text: &str, what: &str) -> Result<String, Fail> {
    let t = cut(&text.replace('\n', " "), 80);
    if t.chars().count() >= 2 { Ok(t) } else { fail(400, format!("Please enter {what}.")) }
}

pub fn put_token(c: &Connection, kind: &str, data: Value, expires: i64) -> Result<String, Fail> {
    let t = secret();
    c.execute("INSERT INTO token VALUES(?1,?2,?3,?4)", (hash(&t), kind, data.to_string(), expires))?;
    Ok(t)
}

/// A token works once.
pub fn take_token(c: &Connection, kind: &str, token: &str, now: i64) -> Result<Value, Fail> {
    let d: Option<String> = c.query_row("DELETE FROM token WHERE hash=?1 AND kind=?2 AND expires>?3 RETURNING data", (hash(token), kind, now), |r| r.get(0)).optional()?;
    d.and_then(|d| serde_json::from_str(&d).ok()).ok_or(Fail(400, "This link is no longer valid. Please ask for a new one.".into()))
}

pub fn sign_in(app: &App, c: &Connection, user: i64) -> Out {
    let t = secret();
    c.execute("INSERT INTO session VALUES(?1,?2,?3)", (hash(&t), user, app.now() + SESSION))?;
    Ok(Reply { json: json!({"ok": true}), cookie: Some(app.cookie(&t, SESSION)) })
}

/// The name is what people type on their computers, so it must be unique.
fn free_name(c: &Connection, name: &str, except: i64) -> Result<(), Fail> {
    let taken: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM organization WHERE name=?1 AND id<>?2)", (name, except), |r| r.get(0))?;
    if taken { fail(400, "An organization with this name already exists. Please choose another name, for example with your city.") } else { Ok(()) }
}

fn known(c: &Connection, email: &str) -> Result<bool, Fail> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM user WHERE email=?1)", [email], |r| r.get(0))?)
}

#[derive(Deserialize)]
struct Register {
    organization: String,
    name: String,
    email: String,
    password: String,
}

/// Nothing is created before the address is confirmed, and the answer does not
/// tell whether it is already known.
pub fn register(app: &App, rq: &Rq) -> Out {
    app.limit(format!("register {}", rq.ip), 10, 3600)?;
    if !crate::owner::signup(app)? {
        return fail(403, "Signup is switched off on this server.");
    }
    let r: Register = rq.json()?;
    let (organization, name, email) = (title(&r.organization, "the name of your organization")?, title(&r.name, "your name")?, email(&r.email)?);
    let pass = hash_password(&r.password)?;
    app.limit(format!("mail {email}"), 5, 3600)?;
    let c = app.db();
    free_name(&c, &organization, 0)?;
    if known(&c, &email)? {
        mail(app, &c, None, &email, "You already have an SBHA account", &format!("Somebody, probably you, tried to register with this address.\nYou already have an account. Sign in, or choose \"Forgot password\":\n{}/\n", app.set.public_url))?;
    } else {
        let t = put_token(&c, "register", json!({"organization": organization, "name": name, "email": email, "pass": pass}), app.now() + 86400)?;
        mail(app, &c, None, &email, "Confirm your SBHA registration", &format!("Welcome to SBHA.\n\nOpen this link to create the organization \"{organization}\":\n{}/#/confirm/{t}\n\nThe link works for one day. If you did not register, ignore this message.\n", app.set.public_url))?;
    }
    Ok(json!({"ok": true, "logged": !mail_ready(app, &c)?}).into())
}

#[derive(Deserialize)]
struct Token {
    token: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    password: String,
}

fn new_user(c: &Connection, organization: i64, d: &Value, name: &str, pass: &str, admin: bool, now: i64) -> Result<i64, Fail> {
    c.execute("INSERT INTO user(organization_id,email,name,pass,admin,created) VALUES(?1,?2,?3,?4,?5,?6)", (organization, d["email"].as_str(), name, pass, admin, now))?;
    Ok(c.last_insert_rowid())
}

pub fn confirm(app: &App, rq: &Rq) -> Out {
    app.limit(format!("token {}", rq.ip), 30, 900)?;
    let t: Token = rq.json()?;
    let mut db = app.db();
    let c = db.transaction()?;
    let d = take_token(&c, "register", &t.token, app.now())?;
    if known(&c, d["email"].as_str().unwrap_or(""))? {
        return fail(400, "You already have an account. Please sign in.");
    }
    let organization = d["organization"].as_str().unwrap_or("");
    free_name(&c, organization, 0)?;
    c.execute("INSERT INTO organization(name,created) VALUES(?1,?2)", (organization, app.now()))?;
    let id = c.last_insert_rowid();
    let user = new_user(&c, id, &d, d["name"].as_str().unwrap_or(""), d["pass"].as_str().unwrap_or(""), true, app.now())?;
    let r = sign_in(app, &c, user)?;
    c.commit()?;
    Ok(r)
}

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

pub fn login(app: &App, rq: &Rq) -> Out {
    let l: Login = rq.json()?;
    let mail = l.email.trim().to_lowercase();
    app.limit(format!("login {}", rq.ip), 50, 900)?;
    app.limit(format!("login {} {}", rq.ip, cut(&mail, 200)), 10, 900)?;
    if l.password.len() > 200 {
        return fail(403, "The email address or the password is wrong.");
    }
    let found: Option<(i64, String)> = app.db().query_row("SELECT id, pass FROM user WHERE email=?1", [&mail], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    if !right(&l.password, found.as_ref().map(|f| f.1.as_str())) {
        return fail(403, "The email address or the password is wrong.");
    }
    sign_in(app, &app.db(), found.expect("checked by right()").0)
}

pub fn logout(app: &App, rq: &Rq) -> Out {
    if let Some(h) = app.session(rq) {
        app.db().execute("DELETE FROM session WHERE hash=?1", [h])?;
    }
    Ok(Reply { json: json!({"ok": true}), cookie: Some(app.cookie("", 0)) })
}

#[derive(Deserialize)]
struct Mail {
    email: String,
    #[serde(default)]
    admin: bool,
}

pub fn forgot(app: &App, rq: &Rq) -> Out {
    app.limit(format!("forgot {}", rq.ip), 10, 3600)?;
    let e = email(&rq.json::<Mail>()?.email)?;
    app.limit(format!("mail {e}"), 5, 3600)?;
    let c = app.db();
    let id: Option<i64> = c.query_row("SELECT id FROM user WHERE email=?1", [&e], |r| r.get(0)).optional()?;
    if let Some(id) = id {
        let t = put_token(&c, "reset", json!({"user": id}), app.now() + 3600)?;
        mail(app, &c, None, &e, "New SBHA password", &format!("Open this link to choose a new password:\n{}/#/reset/{t}\n\nThe link works for one hour. If you did not ask for it, ignore this message.\n", app.set.public_url))?;
    }
    Ok(json!({"ok": true, "logged": !mail_ready(app, &c)?}).into())
}

pub fn reset(app: &App, rq: &Rq) -> Out {
    app.limit(format!("token {}", rq.ip), 30, 900)?;
    let t: Token = rq.json()?;
    let pass = hash_password(&t.password)?;
    let mut db = app.db();
    let c = db.transaction()?;
    let user = take_token(&c, "reset", &t.token, app.now())?["user"].as_i64().unwrap_or(0);
    if c.execute("UPDATE user SET pass=?2 WHERE id=?1", (user, pass))? == 0 {
        return fail(400, "This account no longer exists.");
    }
    c.execute("DELETE FROM session WHERE user_id=?1", [user])?;
    let r = sign_in(app, &c, user)?;
    c.commit()?;
    Ok(r)
}

#[derive(Deserialize)]
struct NewPassword {
    old: String,
    password: String,
}

pub fn password(app: &App, rq: &Rq) -> Out {
    let u = app.anybody(rq)?;
    app.limit(format!("password {}", u.id), 10, 900)?;
    let p: NewPassword = rq.json()?;
    let stored: String = app.db().query_row("SELECT pass FROM user WHERE id=?1", [u.id], |r| r.get(0))?;
    if p.old.len() > 200 || !right(&p.old, Some(&stored)) {
        return fail(403, "The present password is wrong.");
    }
    let new = hash_password(&p.password)?;
    let mut db = app.db();
    let c = db.transaction()?;
    c.execute("UPDATE user SET pass=?2 WHERE id=?1", (u.id, new))?;
    c.execute("DELETE FROM session WHERE user_id=?1", [u.id])?;
    let r = sign_in(app, &c, u.id)?;
    c.commit()?;
    Ok(r)
}

pub fn me(app: &App, rq: &Rq) -> Out {
    let u = app.anybody(rq)?;
    if u.organization == 0 {
        return Ok(json!({"id": u.id, "name": u.name, "email": u.email, "super": true}).into());
    }
    let c = app.db();
    let organization: String = c.query_row("SELECT name FROM organization WHERE id=?1", [u.organization], |r| r.get(0))?;
    let alerts: bool = c.query_row("SELECT email_alerts FROM user WHERE id=?1", [u.id], |r| r.get(0))?;
    Ok(json!({"id": u.id, "name": u.name, "email": u.email, "admin": u.admin, "organization": organization, "email_alerts": alerts}).into())
}

#[derive(Deserialize)]
struct On {
    on: bool,
}

pub fn my_alerts(app: &App, rq: &Rq) -> Out {
    let u = app.user(rq)?;
    app.db().execute("UPDATE user SET email_alerts=?2 WHERE id=?1", (u.id, rq.json::<On>()?.on))?;
    Ok(json!({"ok": true}).into())
}

pub fn organization(app: &App, rq: &Rq) -> Out {
    let u = app.user(rq)?;
    let c = app.db();
    let mut j = c.query_row("SELECT name, silence_hours, webhook_url, webhook_secret FROM organization WHERE id=?1", [u.organization], |r| {
        Ok(json!({"name": r.get::<_, String>(0)?, "silence_hours": r.get::<_, i64>(1)?, "webhook_url": r.get::<_, String>(2)?, "webhook_secret": r.get::<_, String>(3)?}))
    })?;
    if !u.admin {
        for k in ["webhook_url", "webhook_secret"] {
            j[k] = Value::Null;
        }
    }
    let rows = |sql: &str, f: fn(&rusqlite::Row) -> rusqlite::Result<Value>| -> rusqlite::Result<Vec<Value>> { c.prepare(sql)?.query_map([u.organization], f)?.collect() };
    j["users"] = rows("SELECT id, name, email, admin, email_alerts FROM user WHERE organization_id=?1 ORDER BY name", |r| {
        Ok(json!({"id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "email": r.get::<_, String>(2)?, "admin": r.get::<_, bool>(3)?, "email_alerts": r.get::<_, bool>(4)?}))
    })?
    .into();
    j["telegram"] = rows("SELECT id, title FROM telegram WHERE organization_id=?1 ORDER BY id", |r| Ok(json!({"id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(1)?})))?.into();
    j["telegram_ready"] = (!app.bot.lock().unwrap_or_else(|e| e.into_inner()).is_empty()).into();
    j["mail_ready"] = mail_ready(app, &c)?.into();
    j["server"] = app.set.public_url.clone().into();
    Ok(j.into())
}

#[derive(Deserialize)]
struct Organization {
    name: String,
    silence_hours: i64,
    webhook_url: String,
}

pub fn change_organization(app: &App, rq: &Rq) -> Out {
    let u = app.admin(rq)?;
    let n: Organization = rq.json()?;
    let url = n.webhook_url.trim();
    if !(1..=720).contains(&n.silence_hours) {
        return fail(400, "Hours of silence must be between 1 and 720.");
    }
    if !url.is_empty() {
        crate::alerts::check_webhook(app, url)?;
    }
    let name = title(&n.name, "the name of your organization")?;
    let c = app.db();
    free_name(&c, &name, u.organization)?;
    c.execute(
        "UPDATE organization SET name=?2, silence_hours=?3, webhook_url=?4, webhook_secret=CASE WHEN ?4='' THEN '' WHEN webhook_secret='' THEN ?5 ELSE webhook_secret END WHERE id=?1",
        (u.organization, name, n.silence_hours, url, secret()),
    )?;
    Ok(json!({"ok": true}).into())
}

pub fn invite(app: &App, rq: &Rq) -> Out {
    let u = app.admin(rq)?;
    app.limit(format!("invite {}", u.organization), 30, 3600)?;
    let m: Mail = rq.json()?;
    let e = email(&m.email)?;
    app.limit(format!("mail {e}"), 5, 3600)?;
    let c = app.db();
    let organization: String = c.query_row("SELECT name FROM organization WHERE id=?1", [u.organization], |r| r.get(0))?;
    // An address belongs to one organization. This is only said to its owner.
    if known(&c, &e)? {
        mail(app, &c, None, &e, "SBHA invitation", &format!("{} invited you to \"{organization}\" on SBHA, but this address already has an account.\nTo join, use another address.\n", u.name))?;
    } else {
        let t = put_token(&c, "invite", json!({"organization": u.organization, "email": e, "admin": m.admin}), app.now() + 7 * 86400)?;
        mail(app, &c, None, &e, &format!("Invitation to {organization} on SBHA"), &format!("{} invites you to see the computers of \"{organization}\".\n\nOpen this link to choose your password:\n{}/#/invite/{t}\n\nThe link works for one week.\n", u.name, app.set.public_url))?;
    }
    Ok(json!({"ok": true, "logged": !mail_ready(app, &c)?}).into())
}

pub fn accept(app: &App, rq: &Rq) -> Out {
    app.limit(format!("token {}", rq.ip), 30, 900)?;
    let t: Token = rq.json()?;
    let (name, pass) = (title(&t.name, "your name")?, hash_password(&t.password)?);
    let mut db = app.db();
    let c = db.transaction()?;
    let d = take_token(&c, "invite", &t.token, app.now())?;
    if known(&c, d["email"].as_str().unwrap_or(""))? {
        return fail(400, "You already have an account. Please sign in.");
    }
    let id = new_user(&c, d["organization"].as_i64().unwrap_or(0), &d, &name, &pass, d["admin"] == true, app.now())?;
    let r = sign_in(app, &c, id)?;
    c.commit()?;
    Ok(r)
}

#[derive(Deserialize)]
struct UserChange {
    #[serde(default)]
    remove: bool,
    #[serde(default)]
    admin: bool,
}

pub fn change_user(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    if u.id == id {
        return fail(400, "You cannot remove yourself or change your own role.");
    }
    let n: UserChange = rq.json()?;
    let c = app.db();
    let done = if n.remove {
        c.execute("DELETE FROM user WHERE id=?1 AND organization_id=?2", (id, u.organization))?
    } else {
        c.execute("UPDATE user SET admin=?3 WHERE id=?1 AND organization_id=?2", (id, u.organization, n.admin))?
    };
    if done == 0 { fail(404, "Not found.") } else { Ok(json!({"ok": true}).into()) }
}

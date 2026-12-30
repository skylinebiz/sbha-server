//! Problems, silence, and telling people: email, Telegram and webhook.

use crate::app::*;
use hmac::{Hmac, Mac};
use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

pub const SILENCE: &str = "silence";

// ---------------------------------------------------------------- problems

/// Compare confirmed failures of one reading with the open problems.
pub fn note(c: &Connection, computer: i64, down: &BTreeMap<String, String>, at: i64) -> Result<(), Fail> {
    let open: Vec<(i64, String)> = c.prepare_cached("SELECT id, item FROM event WHERE computer_id=?1 AND ended IS NULL AND item<>?2")?.query_map((computer, SILENCE), |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    for (id, item) in &open {
        if !down.keys().any(|k| cut(k, 200) == *item) {
            c.execute("UPDATE event SET ended=MAX(?2,started) WHERE id=?1", (id, at))?;
        }
    }
    for (item, text) in down.iter().take(200) {
        let (item, text) = (cut(item, 200), cut(text, 300));
        if !open.iter().any(|o| o.1 == item) {
            c.execute("INSERT OR IGNORE INTO event(computer_id,item,text,started) VALUES(?1,?2,?3,?4)", (computer, item, text, at))?;
        }
    }
    Ok(())
}

/// The computer reported again.
pub fn back(c: &Connection, computer: i64, now: i64) -> Result<(), Fail> {
    c.execute("UPDATE event SET ended=?2 WHERE computer_id=?1 AND item=?3 AND ended IS NULL", (computer, now, SILENCE))?;
    Ok(())
}

/// One message about everything nobody was told yet.
pub fn tell(app: &App, c: &Connection, computer: i64) -> Result<(), Fail> {
    // Over before anybody was told: not worth waking somebody.
    c.execute("UPDATE event SET told_end=1 WHERE computer_id=?1 AND ended IS NOT NULL AND told=0 AND told_end=0", [computer])?;
    let get = |cond: &str| -> rusqlite::Result<Vec<String>> { c.prepare_cached(&format!("SELECT text FROM event WHERE computer_id=?1 AND {cond} ORDER BY id"))?.query_map([computer], |r| r.get(0))?.collect() };
    let new = get("ended IS NULL AND told=0")?;
    let over = get("ended IS NOT NULL AND told=1 AND told_end=0")?;
    if new.is_empty() && over.is_empty() {
        return Ok(());
    }
    let still = get("ended IS NULL AND told=1")?;
    c.execute("UPDATE event SET told=1 WHERE computer_id=?1 AND ended IS NULL", [computer])?;
    c.execute("UPDATE event SET told_end=1 WHERE computer_id=?1 AND ended IS NOT NULL", [computer])?;
    let (org, name, branch): (i64, String, String) = c.query_row("SELECT organization_id, name, branch FROM computer WHERE id=?1", [computer], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let who = if branch.is_empty() { name.clone() } else { format!("{name} ({branch})") };
    let subject = match (new.len(), over.len()) {
        (0, _) if still.is_empty() => format!("OK again: {who}"),
        (0, _) => format!("Partly OK again: {who}"),
        (1, _) => format!("PROBLEM: {who}: {}", new[0]),
        (n, _) => format!("{n} PROBLEMS: {who}"),
    };
    let mut body = String::new();
    for (title, list) in [("New", &new), ("Over", &over), ("Still open", &still)] {
        if !list.is_empty() {
            body += &format!("{title}:\n{}\n\n", list.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n"));
        }
    }
    body += &format!("{}/#/computer/{computer}\n", app.set.public_url);
    let data = json!({"computer": name, "branch": branch, "new": new, "over": over, "still_open": still, "link": format!("{}/#/computer/{computer}", app.set.public_url), "at": app.now()});
    queue(app, c, org, &cut(&subject.replace('\n', " "), 180), &body, &data)
}

fn put(app: &App, c: &Connection, org: Option<i64>, channel: &str, target: &str, subject: &str, body: &str) -> Result<(), Fail> {
    c.execute("INSERT INTO outbox(organization_id,channel,target,subject,body,created,next) VALUES(?1,?2,?3,?4,?5,?6,?6)", (org, channel, target, subject, body, app.now()))?;
    Ok(())
}

fn queue(app: &App, c: &Connection, org: i64, subject: &str, body: &str, data: &Value) -> Result<(), Fail> {
    let list = |sql: &str| -> rusqlite::Result<Vec<String>> { c.prepare_cached(sql)?.query_map([org], |r| r.get(0))?.collect() };
    if mail_ready(app, c)? {
        for to in list("SELECT email FROM user WHERE organization_id=?1 AND email_alerts=1")? {
            put(app, c, Some(org), "mail", &to, subject, body)?;
        }
    }
    for chat in list("SELECT CAST(chat_id AS TEXT) FROM telegram WHERE organization_id=?1")? {
        put(app, c, Some(org), "telegram", &chat, subject, body)?;
    }
    let url: String = c.query_row("SELECT webhook_url FROM organization WHERE id=?1", [org], |r| r.get(0))?;
    if !url.is_empty() {
        put(app, c, Some(org), "webhook", &url, subject, &data.to_string())?;
    }
    Ok(())
}

pub fn test(app: &App, rq: &Rq) -> Out {
    let u = app.admin(rq)?;
    app.limit(format!("test {}", u.organization), 10, 3600)?;
    let c = app.db();
    let count = |c: &Connection| c.query_row("SELECT COUNT(*) FROM outbox WHERE organization_id=?1", [u.organization], |r| r.get::<_, i64>(0));
    let before = count(&c)?;
    queue(app, &c, u.organization, "SBHA test alert", &format!("Alerts for your organization arrive here.\n{}\n", app.set.public_url), &json!({"test": true, "at": app.now()}))?;
    let n = count(&c)? - before;
    if n == 0 {
        return fail(400, "Nobody would be told: set up email, Telegram or a webhook first.");
    }
    Ok(json!({"ok": true, "sent": n}).into())
}

/// While the server itself was off, nobody could report. So silence counts from
/// the moment it was back.
pub fn silence(app: &App) -> Result<(), Fail> {
    let mut db = app.db();
    let c = db.transaction()?;
    let now = app.now();
    let num = |k: &str| app.meta(&c, k).map(|v| v.parse::<i64>().unwrap_or(0));
    let (tick, mut since) = (num("tick")?, num("up_since")?);
    if tick == 0 || now - tick > 900 {
        since = now;
        app.set_meta(&c, "up_since", &now.to_string())?;
    }
    app.set_meta(&c, "tick", &now.to_string())?;
    let sql = "SELECT k.id, k.last_seen, o.silence_hours FROM computer k JOIN organization o ON o.id=k.organization_id WHERE k.accepted AND NOT k.blocked
               AND MAX(k.last_seen,?2) < ?1 - o.silence_hours*3600 AND NOT EXISTS(SELECT 1 FROM event e WHERE e.computer_id=k.id AND e.item='silence' AND e.ended IS NULL)";
    let quiet: Vec<(i64, i64, i64)> = c.prepare(sql)?.query_map((now, since), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    for (id, last, hours) in quiet {
        c.execute("INSERT INTO event(computer_id,item,text,started) VALUES(?1,?2,?3,?4)", (id, SILENCE, format!("No report for more than {hours} hours"), last))?;
        tell(app, &c, id)?;
    }
    c.commit()?;
    Ok(())
}

// -------------------------------------------------------------------- mail

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Smtp {
    pub host: String,
    pub port: u16,
    /// "tls" (usually port 465), "starttls" (usually 587) or "none".
    pub security: String,
    pub user: String,
    pub password: String,
    pub from: String,
}

pub fn smtp(app: &App, c: &Connection) -> Result<Smtp, Fail> {
    Ok(serde_json::from_str(&app.meta(c, "smtp")?).unwrap_or_default())
}

pub fn mail_ready(app: &App, c: &Connection) -> Result<bool, Fail> {
    Ok(!app.meta(c, "smtp")?.is_empty())
}

pub fn transport(m: &Smtp) -> Result<SmtpTransport, String> {
    m.from.parse::<Mailbox>().map_err(|_| "The sender must look like SBHA <alerts@example.com>.")?;
    if m.port == 0 {
        return Err("Please enter the port of the mail server, usually 465 or 587.".into());
    }
    let tls = || TlsParameters::new(m.host.clone()).map_err(|e| e.to_string());
    let tls = match m.security.as_str() {
        "tls" => Tls::Wrapper(tls()?),
        "starttls" => Tls::Required(tls()?),
        "none" if m.user.is_empty() => Tls::None,
        "none" => return Err("Without encryption no user name and password can be used.".into()),
        _ => return Err("Encryption must be tls, starttls or none.".into()),
    };
    let mut b = SmtpTransport::builder_dangerous(&m.host).port(m.port).tls(tls).timeout(Some(Duration::from_secs(20)));
    if !m.user.is_empty() {
        b = b.credentials(Credentials::new(m.user.clone(), m.password.clone()));
    }
    Ok(b.build())
}

pub fn send_mail(m: &Smtp, to: &str, subject: &str, body: &str) -> Result<(), String> {
    let msg = Message::builder()
        .from(m.from.parse().map_err(|_| "the sender address is not valid")?)
        .to(to.parse().map_err(|_| "the address is not valid")?)
        .subject(subject)
        .header(lettre::message::header::ContentType::TEXT_PLAIN)
        .body(body.to_string())
        .map_err(|e| e.to_string())?;
    transport(m)?.send(&msg).map(|_| ()).map_err(|e| e.to_string())
}

/// For links such as "confirm your address". Without email settings they go to
/// the server log, where only the owner of the server can read them.
pub fn mail(app: &App, c: &Connection, org: Option<i64>, to: &str, subject: &str, body: &str) -> Result<(), Fail> {
    if mail_ready(app, c)? {
        return put(app, c, org, "mail", to, subject, body);
    }
    println!("--- email is not set up; message for {to}: {subject}\n{body}---");
    Ok(())
}

// ----------------------------------------------------------------- webhook

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_multicast() || a.is_broadcast() || a.is_documentation()
                || o[0] == 0 || o[0] >= 240 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 192 && o[1] == 0 && o[2] == 0) || (o[0] == 198 && (18..20).contains(&o[1])))
        }
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => public(v4.into()),
            // Only the normal internet range, without the 6to4 and Teredo tunnels.
            None => {
                let s = a.segments();
                (s[0] & 0xe000) == 0x2000 && s[0] != 0x2002 && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 0xdb8))
            }
        },
    }
}

/// Anybody can register and enter an address here, so it must not lead into the
/// network of the server. Checked for the address really connected to.
fn outside(netloc: &str, private: bool) -> std::io::Result<Vec<SocketAddr>> {
    let all: Vec<SocketAddr> = netloc.to_socket_addrs()?.filter(|a| private || public(a.ip())).collect();
    if all.is_empty() { Err(std::io::Error::other("this address is not on the public internet")) } else { Ok(all) }
}

pub fn check_webhook(app: &App, url: &str) -> Result<(), Fail> {
    let ok = url.len() <= 1000 && !url.contains(|c: char| c.is_whitespace() || c.is_control()) && (url.starts_with("https://") || app.set.private_webhooks && url.starts_with("http://")) && url.split("://").nth(1).is_some_and(|r| r.len() > 3 && !r.split('/').next().unwrap_or("").contains('@'));
    if ok { Ok(()) } else { fail(400, "The webhook must be a complete https:// address.") }
}

fn client() -> ureq::AgentBuilder {
    ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).redirects(0).user_agent(concat!("sbha-server/", env!("CARGO_PKG_VERSION")))
}

fn webhook(app: &App, url: &str, secret: &str, body: &str) -> Result<(), String> {
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).expect("any length");
    mac.update(body.as_bytes());
    let sig: String = mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
    let private = app.set.private_webhooks;
    let r = client().resolver(move |n: &str| outside(n, private)).build().post(url).set("Content-Type", "application/json").set("X-SBHA-Signature", &format!("sha256={sig}")).send_string(body);
    match r {
        Ok(r) if r.status() < 300 => Ok(()),
        Ok(r) | Err(ureq::Error::Status(_, r)) => Err(format!("the webhook answered {}", r.status())),
        Err(e) => Err(format!("the webhook cannot be reached: {}", e.kind())),
    }
}

// ---------------------------------------------------------------- Telegram

/// Errors never contain the address, because the token is part of it.
fn telegram(app: &App, method: &str, data: Value) -> Result<Value, String> {
    let url = format!("{}/bot{}/{method}", app.set.telegram_api, app.set.telegram_token);
    let r = client().timeout(Duration::from_secs(70)).build().post(&url).send_json(data);
    match r {
        Ok(r) => r.into_json::<Value>().map(|j| j["result"].clone()).map_err(|_| "Telegram gave no readable answer".into()),
        Err(ureq::Error::Status(s, r)) => Err(format!("Telegram answered {s}: {}", r.into_json::<Value>().ok().and_then(|j| Some(j["description"].as_str()?.to_string())).unwrap_or_default())),
        Err(e) => Err(format!("Telegram cannot be reached: {}", e.kind())),
    }
}

pub fn telegram_link(app: &App, rq: &Rq) -> Out {
    let u = app.admin(rq)?;
    let bot = app.bot.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if bot.is_empty() {
        return fail(400, "Telegram is not set up on this server.");
    }
    let c = app.db();
    let t = secret()[..32].to_string();
    c.execute("INSERT INTO token VALUES(?1,'telegram',?2,?3)", (hash(&t), json!({"organization": u.organization}).to_string(), app.now() + 3600))?;
    Ok(json!({"link": format!("https://t.me/{bot}?start={t}"), "group_link": format!("https://t.me/{bot}?startgroup={t}")}).into())
}

pub fn telegram_remove(app: &App, rq: &Rq, id: i64) -> Out {
    let u = app.admin(rq)?;
    app.db().execute("DELETE FROM telegram WHERE id=?1 AND organization_id=?2", (id, u.organization))?;
    Ok(json!({"ok": true}).into())
}

/// Returns the answer for the chat.
pub fn telegram_message(app: &App, m: &Value) -> Option<String> {
    let token = m["text"].as_str()?.strip_prefix("/start")?.split_whitespace().last()?.to_string();
    let chat = m["chat"]["id"].as_i64()?;
    let title = m["chat"]["title"].as_str().or(m["chat"]["username"].as_str()).or(m["chat"]["first_name"].as_str()).unwrap_or("Telegram");
    let c = app.db();
    let Ok(d) = crate::accounts::take_token(&c, "telegram", &token, app.now()) else { return Some("This link is no longer valid. Please create a new one on the SBHA page.".into()) };
    let org = d["organization"].as_i64()?;
    c.execute("INSERT OR IGNORE INTO telegram(organization_id,chat_id,title) VALUES(?1,?2,?3)", (org, chat, cut(title, 80))).ok()?;
    let name: String = c.query_row("SELECT name FROM organization WHERE id=?1", [org], |r| r.get(0)).ok()?;
    Some(format!("Connected. Alerts of \"{name}\" arrive here."))
}

/// Runs for ever in its own thread.
pub fn telegram_loop(app: &App) {
    if app.set.telegram_token.is_empty() {
        return;
    }
    let mut offset = 0;
    loop {
        if app.bot.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            match telegram(app, "getMe", json!({})) {
                Ok(j) => *app.bot.lock().unwrap_or_else(|e| e.into_inner()) = j["username"].as_str().unwrap_or("").into(),
                Err(e) => eprintln!("{e}"),
            }
        }
        match telegram(app, "getUpdates", json!({"offset": offset, "timeout": 50, "allowed_updates": ["message"]})) {
            Ok(list) => {
                for u in list.as_array().into_iter().flatten() {
                    offset = offset.max(u["update_id"].as_i64().unwrap_or(0) + 1);
                    if let Some(text) = telegram_message(app, &u["message"]) {
                        let _ = telegram(app, "sendMessage", json!({"chat_id": u["message"]["chat"]["id"], "text": text}));
                    }
                }
            }
            Err(e) => {
                eprintln!("{e}");
                std::thread::sleep(Duration::from_secs(30));
            }
        }
    }
}

// ----------------------------------------------------------------- sending

/// Sends what is due. Failures are tried again, for two days at most.
pub fn deliver(app: &App) -> Result<(), Fail> {
    for _ in 0..50 {
        let sql = "SELECT o.id, o.channel, o.target, o.subject, o.body, o.attempts, COALESCE(g.webhook_secret,'') FROM outbox o LEFT JOIN organization g ON g.id=o.organization_id WHERE o.next<=?1 ORDER BY o.next LIMIT 1";
        type Row = (i64, String, String, String, String, i64, String);
        let (row, m) = {
            let c = app.db();
            let row: Option<Row> = c.query_row(sql, [app.now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))).optional()?;
            (row, smtp(app, &c)?)
        };
        let Some((id, channel, target, subject, body, attempts, secret)) = row else { return Ok(()) };
        let result = match channel.as_str() {
            "mail" if m.host.is_empty() => Err("email is not set up".into()),
            "mail" => send_mail(&m, &target, &subject, &body),
            "telegram" => telegram(app, "sendMessage", json!({"chat_id": target.parse::<i64>().unwrap_or(0), "text": format!("{subject}\n\n{body}"), "link_preview_options": {"is_disabled": true}})).map(|_| ()),
            _ => webhook(app, &target, &secret, &body),
        };
        let c = app.db();
        match result {
            Ok(()) => {
                c.execute("DELETE FROM outbox WHERE id=?1", [id])?;
            }
            Err(e) if attempts >= 12 => {
                eprintln!("{channel} message given up: {e}");
                c.execute("DELETE FROM outbox WHERE id=?1", [id])?;
            }
            Err(e) => {
                let wait = [60, 120, 300, 900, 1800, 3600].get(attempts as usize).copied().unwrap_or(4 * 3600);
                c.execute("UPDATE outbox SET attempts=attempts+1, next=?2, error=?3 WHERE id=?1", (id, app.now() + wait, cut(&e, 300)))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhooks_stay_out_of_private_networks() {
        for bad in ["127.0.0.1", "10.1.2.3", "172.17.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fd00::1", "fe80::1", "::ffff:10.0.0.1", "64:ff9b::a00:1", "2002:a00:1::"] {
            assert!(!public(bad.parse().unwrap()), "{bad}");
        }
        assert!(public("1.1.1.1".parse().unwrap()) && public("2606:4700::1111".parse().unwrap()));
        assert!(outside("127.0.0.1:80", false).is_err() && outside("127.0.0.1:80", true).is_ok());
    }
}

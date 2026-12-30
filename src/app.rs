//! What every part shares: settings, database, replies, sign-in and limits.

use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, MutexGuard};

pub struct Settings {
    /// Address people use, for links in messages. No slash at the end.
    pub public_url: String,
    pub trust_proxy: bool,
    pub max_computers: i64,
    pub telegram_token: String,
    pub telegram_api: String,
    /// Only for tests: webhooks to private addresses and without HTTPS.
    pub private_webhooks: bool,
}

impl Settings {
    pub fn from_env() -> Result<Settings, String> {
        let get = |k: &str| std::env::var(k).unwrap_or_default().trim().to_string();
        let yes = |k: &str, d: bool| match get(k).to_ascii_lowercase().as_str() {
            "" => Ok(d),
            "yes" | "true" | "1" | "on" => Ok(true),
            "no" | "false" | "0" | "off" => Ok(false),
            v => Err(format!("{k} must be yes or no (it is {v:?})")),
        };
        let s = Settings {
            public_url: get("SBHA_PUBLIC_URL").trim_end_matches('/').into(),
            trust_proxy: yes("SBHA_TRUST_PROXY", false)?,
            max_computers: match get("SBHA_MAX_COMPUTERS").as_str() {
                "" => 500,
                n => n.parse().map_err(|_| "SBHA_MAX_COMPUTERS must be a number")?,
            },
            telegram_token: get("SBHA_TELEGRAM_TOKEN"),
            telegram_api: Some(get("SBHA_TELEGRAM_API")).filter(|v| !v.is_empty()).unwrap_or("https://api.telegram.org".into()),
            private_webhooks: yes("SBHA_TEST_PRIVATE_WEBHOOKS", false)?,
        };
        if !(s.public_url.starts_with("https://") || s.public_url.starts_with("http://")) {
            return Err("SBHA_PUBLIC_URL must be set to the address of this server, for example https://health.example.com".into());
        }
        Ok(s)
    }
}

pub struct App {
    pub set: Settings,
    db: Mutex<Connection>,
    limits: Mutex<HashMap<String, (u32, i64)>>,
    /// Added to the clock; only tests change it.
    pub shift: AtomicI64,
    pub bot: Mutex<String>,
}

#[derive(Debug)]
pub struct Fail(pub u16, pub String);

pub fn fail<T>(code: u16, text: impl Into<String>) -> Result<T, Fail> {
    Err(Fail(code, text.into()))
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Fail {
        eprintln!("database: {e}");
        Fail(500, "The server has a problem with its database. Please try again later.".into())
    }
}

#[derive(Debug)]
pub struct Reply {
    pub json: Value,
    pub cookie: Option<String>,
}

impl From<Value> for Reply {
    fn from(json: Value) -> Reply {
        Reply { json, cookie: None }
    }
}

pub type Out = Result<Reply, Fail>;

#[derive(Default)]
pub struct Rq {
    pub post: bool,
    pub path: String,
    pub query: String,
    pub cookie: String,
    pub bearer: String,
    /// The header our own page sends. Another web site cannot.
    pub ours: bool,
    pub ip: String,
    pub body: Vec<u8>,
}

impl Rq {
    pub fn json<T: serde::de::DeserializeOwned>(&self) -> Result<T, Fail> {
        serde_json::from_slice(&self.body).map_err(|e| Fail(400, format!("The request is not understood: {e}")))
    }
    pub fn param(&self, k: &str) -> Option<&str> {
        self.query.split('&').filter_map(|p| p.split_once('=')).find(|(n, _)| *n == k).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone)]
pub struct User {
    pub id: i64,
    pub organization: i64,
    pub email: String,
    pub name: String,
    pub admin: bool,
}

pub fn hash(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("the system has random numbers");
    b
}

pub fn secret() -> String {
    random::<32>().iter().map(|b| format!("{b:02x}")).collect()
}

/// Shown on the computer and on the page, so an administrator can tell the
/// right computer from a stranger that typed the same name.
pub fn pair_code(key_hash: &str) -> String {
    format!("{}-{}", &key_hash[..4], &key_hash[4..8]).to_ascii_uppercase()
}


pub fn cut(s: &str, max: usize) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect();
    s.trim().to_string()
}

pub const SESSION: i64 = 30 * 86400;

impl App {
    pub fn new(set: Settings, db: Connection) -> App {
        App { set, db: Mutex::new(db), limits: Default::default(), shift: AtomicI64::new(0), bot: Default::default() }
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn now(&self) -> i64 {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        t + self.shift.load(Ordering::Relaxed)
    }

    /// Fails after `max` calls with the same key within `secs`.
    pub fn limit(&self, key: String, max: u32, secs: i64) -> Result<(), Fail> {
        let now = self.now();
        let mut m = self.limits.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() > 50_000 {
            m.retain(|_, (_, end)| *end > now);
        }
        let e = m.entry(key).or_insert((0, now + secs));
        if e.1 <= now {
            *e = (0, now + secs);
        }
        e.0 += 1;
        if e.0 > max {
            return fail(429, format!("Too many tries. Please wait {} minutes.", (e.1 - now) / 60 + 1));
        }
        Ok(())
    }

    fn cookie_name(&self) -> &'static str {
        // The prefix makes browsers insist on Secure and this exact host.
        if self.set.public_url.starts_with("https://") { "__Host-sbha" } else { "sbha" }
    }

    pub fn cookie(&self, value: &str, age: i64) -> String {
        let secure = if self.set.public_url.starts_with("https://") { "; Secure" } else { "" };
        format!("{}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}", self.cookie_name())
    }

    pub fn session(&self, rq: &Rq) -> Option<String> {
        rq.cookie.split(';').filter_map(|c| c.trim().split_once('=')).find(|(n, _)| *n == self.cookie_name()).map(|(_, v)| hash(v))
    }

    /// Anybody signed in, the super admin included (organization 0).
    pub fn anybody(&self, rq: &Rq) -> Result<User, Fail> {
        let Some(h) = self.session(rq) else { return fail(401, "Please sign in.") };
        let sql = "SELECT u.id, u.organization_id, u.email, u.name, u.admin FROM session s JOIN user u ON u.id=s.user_id WHERE s.hash=?1 AND s.expires>?2";
        let u = self.db().query_row(sql, (h, self.now()), |r| Ok(User { id: r.get(0)?, organization: r.get::<_, Option<i64>>(1)?.unwrap_or(0), email: r.get(2)?, name: r.get(3)?, admin: r.get(4)? })).optional()?;
        u.ok_or(Fail(401, "Please sign in.".into()))
    }

    pub fn user(&self, rq: &Rq) -> Result<User, Fail> {
        let u = self.anybody(rq)?;
        if u.organization != 0 { Ok(u) } else { fail(403, "The super admin does not belong to an organization.") }
    }

    pub fn super_admin(&self, rq: &Rq) -> Result<User, Fail> {
        let u = self.anybody(rq)?;
        if u.organization == 0 { Ok(u) } else { fail(403, "Only the super admin can do this.") }
    }

    pub fn meta(&self, c: &Connection, k: &str) -> Result<String, Fail> {
        Ok(c.query_row("SELECT v FROM meta WHERE k=?1", [k], |r| r.get(0)).optional()?.unwrap_or_default())
    }

    pub fn set_meta(&self, c: &Connection, k: &str, v: &str) -> Result<(), Fail> {
        c.execute("INSERT INTO meta VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=excluded.v", (k, v))?;
        Ok(())
    }

    pub fn admin(&self, rq: &Rq) -> Result<User, Fail> {
        let u = self.user(rq)?;
        if u.admin { Ok(u) } else { fail(403, "Only an administrator of your organization can do this.") }
    }

    /// Every request ends up here.
    pub fn handle(&self, rq: &Rq) -> Out {
        let parts: Vec<&str> = rq.path.trim_start_matches("/api/").split('/').collect();
        if let ["v1", what] = parts[..] {
            return match (rq.post, what) {
                (true, "join") => crate::ingest::join(self, rq),
                (true, "report") => crate::ingest::report(self, rq),
                _ => fail(404, "Not found."),
            };
        }
        if rq.post && !rq.ours {
            return fail(403, "This request did not come from the SBHA page.");
        }
        let id = |s: &str| s.parse::<i64>().map_err(|_| Fail(404, "Not found.".into()));
        use crate::{accounts as a, alerts, fleet as f, owner as o};
        match (rq.post, &parts[..]) {
            (false, ["info"]) => Ok(json!({"signup": o::signup(self)?, "version": env!("CARGO_PKG_VERSION")}).into()),
            (false, ["me"]) => a::me(self, rq),
            (true, ["register"]) => a::register(self, rq),
            (true, ["confirm"]) => a::confirm(self, rq),
            (true, ["login"]) => a::login(self, rq),
            (true, ["logout"]) => a::logout(self, rq),
            (true, ["forgot"]) => a::forgot(self, rq),
            (true, ["reset"]) => a::reset(self, rq),
            (true, ["password"]) => a::password(self, rq),
            (true, ["my-alerts"]) => a::my_alerts(self, rq),
            (false, ["organization"]) => a::organization(self, rq),
            (true, ["organization"]) => a::change_organization(self, rq),
            (true, ["setup"]) => o::setup(self, rq),
            (false, ["super"]) => o::overview(self, rq),
            (true, ["super", "signup"]) => o::set_signup(self, rq),
            (true, ["super", "email"]) => o::set_email(self, rq),
            (true, ["super", "test-email"]) => o::test_email(self, rq),
            (true, ["invite"]) => a::invite(self, rq),
            (true, ["accept"]) => a::accept(self, rq),
            (true, ["users", n]) => a::change_user(self, rq, id(n)?),
            (true, ["telegram", "link"]) => alerts::telegram_link(self, rq),
            (true, ["telegram", n, "remove"]) => alerts::telegram_remove(self, rq, id(n)?),
            (true, ["test-alert"]) => alerts::test(self, rq),
            (false, ["computers"]) => f::list(self, rq),
            (false, ["computers", n]) => f::one(self, rq, id(n)?),
            (true, ["computers", n]) => f::change(self, rq, id(n)?),
            (true, ["computers", n, "accept"]) => f::accept(self, rq, id(n)?),
            (true, ["computers", n, "remove"]) => f::remove(self, rq, id(n)?),
            (true, ["computers", n, "limits"]) => f::set_limits(self, rq, id(n)?),
            (true, ["changes", n, "cancel"]) => f::cancel(self, rq, id(n)?),
            (false, ["history", n]) => f::history(self, rq, id(n)?),
            (false, ["disks"]) => f::disks(self, rq),
            (false, ["events"]) => f::events(self, rq),
            _ => fail(404, "Not found."),
        }
    }
}

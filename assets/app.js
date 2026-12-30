"use strict";
const $ = i => document.getElementById(i), main = $("main");
let me = null, info = {}, timer = 0, ticket = 0;
const WORD = {OK:"OK",HEALTHY:"Healthy",WARN:"Warning",WARNING:"Warning",CRITICAL:"Problem",UNKNOWN:"No data",OFFLINE:"Offline",BLOCKED:"Blocked",WAITING:"Waiting"};

/* Text only ever arrives as text nodes, never as HTML. */
function el(tag, props, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) e[k] = v; else if (k in e && k !== "list" && typeof v !== "string") e[k] = v; else e.setAttribute(k === "cls" ? "class" : k, v === true ? "" : v);
  }
  kids.flat(9).forEach(c => c != null && c !== false && e.append(c));
  return e;
}
const svg = (t, a) => { const e = document.createElementNS("http://www.w3.org/2000/svg", t); for (const k in a) e.setAttribute(k, a[k]); return e; };
const n1 = v => Math.round(v * 10) / 10, pct = v => v == null ? "" : n1(v) + "%";
const size = g => g == null ? "" : g >= 1000 ? n1(g / 1000) + " TB" : Math.round(g) + " GB";
const when = t => new Date(t * 1000).toLocaleString([], {day:"numeric",month:"short",hour:"2-digit",minute:"2-digit"});
const day = t => new Date(t * 1000).toLocaleDateString([], {day:"numeric",month:"short",year:"numeric"});
function span(s) { s = Math.max(0, s); return s < 90 ? "1 min" : s < 5400 ? Math.round(s / 60) + " min" : s < 172800 ? Math.round(s / 3600) + " hours" : Math.round(s / 86400) + " days"; }
const nice = s => String(s || "").replace(/(\d)C\b/g, "$1 °C").replace(/(\d)GB\b/g, "$1 GB");
const st = s => el("span", {cls: "st " + s}, WORD[s] || s);

const ICON = {"": "M3.5 4h13v9h-13zM7.5 16.5h5M10 13v3.5", disks: "M4 3.5h12v13H4zM7 13.5h.1M10 11a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5", events: "M10 4l7 12.5H3zM10 9v3.5M10 14.5v.1", organization: "M4 17V4h8v13M12 8h4v9M2.5 17h15M7 7.5h2M7 11h2", out: "M8 4H4v12h4M12 6.5l3.5 3.5-3.5 3.5M7.5 10h8", account: "M10 10a3 3 0 1 0 0-6 3 3 0 0 0 0 6M4 17c0-3 2.7-5 6-5s6 2 6 5", menu: "M3.5 5.5h13M3.5 10h13M3.5 14.5h13"};
const icon = k => { const s = svg("svg", {class: "icon", viewBox: "0 0 20 20", width: 20, height: 20, "aria-hidden": "true"}); s.append(svg("path", {d: ICON[k]})); return s; };
const seen = (c, now) => now - c.last_seen <= 3 * c.every + 60 ? el("span", {cls: "live"}, "Online") : el("span", {cls: "live no", title: when(c.last_seen)}, "Last seen " + span(now - c.last_seen) + " ago");
async function api(path, body) {
  const o = {headers: {"X-SBHA": "1"}};
  if (body !== undefined) { o.method = "POST"; o.body = JSON.stringify(body); }
  let r, j;
  try { r = await fetch("/api/" + path, o); j = await r.json(); } catch (e) { throw Error("The server cannot be reached. Please try again."); }
  if (!r.ok) { const e = Error(j.error || "Error"); e.code = r.status; throw e; }
  return j;
}
let toastTimer;
function toast(t) { const b = $("toast"); b.textContent = t; b.hidden = false; clearTimeout(toastTimer); toastTimer = setTimeout(() => b.hidden = true, 5000); }
function act(f) { return async ev => { ev.preventDefault(); const b = ev.submitter || ev.currentTarget; b.disabled = true; try { await f(ev); } catch (e) { toast(e.message); } b.disabled = false; }; }
const note = (t, c) => el("div", {cls: "msg " + (c || ""), role: "alert"}, t);
const field = (label, p) => el("label", null, el("span", null, label), el("input", {required: true, ...p}));

/* A form that shows its error inside. send() gets the values. */
function form(fields, button, send) {
  const err = el("div"), f = el("form", null, err, fields, el("button", null, button));
  f.onsubmit = async e => {
    e.preventDefault(); const b = f.querySelector("button:not([type=button])"); b.disabled = true; err.textContent = "";
    const v = {}; for (const x of f.elements) if (x.name) v[x.name] = x.type === "checkbox" ? x.checked : x.value;
    try { await send(v, f); } catch (x) { err.append(note(x.message)); }
    b.disabled = false;
  };
  return f;
}
const gate = (title, text, ...kids) => el("div", {cls: "gate"}, el("img", {src: "/icon.svg", alt: "SBHA", width: "36", height: "36"}), el("div", {cls: "card"}, el("h1", null, title), text && el("p", {cls: "dim"}, text), kids));
const mailField = () => field("Email", {name: "email", type: "email", autocomplete: "username"});
const newPw = (l = "Password (at least 10 characters)") => field(l, {name: "password", type: "password", minLength: 10, autocomplete: "new-password"});
async function enter() { me = await api("me"); location.hash = "#/"; route(); }
const sent = j => j.logged ? "Email is not set up on this server yet. The link is in the server log; ask the person who runs the server." : "Please open the link in the email we just sent.";

const GATES = {
  login: () => gate("Sign in", "Health of all computers of your organization.", form([mailField(), field("Password", {name: "password", type: "password", autocomplete: "current-password"})], "Sign in", async v => { await api("login", v); await enter(); }),
    el("p", {cls: "row"}, el("a", {href: "#/forgot"}, "Forgot password"), info.signup && el("a", {href: "#/register"}, "Create an organization"))),
  register: () => !info.signup ? gate("Signup is switched off", "New organizations cannot be created on this server at the moment.", el("p", null, el("a", {href: "#/login"}, "Sign in"))) :
    gate("Create an organization", "The name is what you type when you install SBHA on a computer.", form([field("Name of the organization", {name: "organization", maxLength: 80, autocomplete: "organization"}), field("Your name", {name: "name", maxLength: 80, autocomplete: "name"}), mailField(), newPw()], "Create", async (v, f) => f.replaceWith(note(sent(await api("register", v)), "OK"))), el("p", null, el("a", {href: "#/login"}, "I already have an account"))),
  forgot: () => gate("New password", "We send you a link.", form([mailField()], "Send link", async (v, f) => f.replaceWith(note(sent(await api("forgot", v)), "OK"))), el("p", null, el("a", {href: "#/login"}, "Back"))),
  confirm: t => gate("Confirm your email address", "One more click and your organization is ready.", form([], "Confirm", async () => { await api("confirm", {token: t}); await enter(); })),
  reset: t => gate("Choose a new password", "", form([newPw()], "Save", async v => { await api("reset", {token: t, password: v.password}); await enter(); })),
  invite: t => gate("Welcome", "Choose your name and password.", form([field("Your name", {name: "name", maxLength: 80, autocomplete: "name"}), newPw()], "Join", async v => { await api("accept", {token: t, ...v}); await enter(); })),
  setup: t => gate("Set up this server", "The super admin decides about signup and email, and sees numbers only.", form([field("Your name", {name: "name", maxLength: 80, autocomplete: "name"}), mailField(), newPw()], "Create super admin", async v => { await api("setup", {token: t, ...v}); await enter(); })),
};

/* ---- overview ---- */
function state(c, now) { return !c.accepted ? "WAITING" : c.blocked ? "BLOCKED" : now - c.last_seen > 3 * c.every + 60 ? "OFFLINE" : c.open ? "CRITICAL" : c.verdict === "CRITICAL" ? "WARNING" : c.verdict; }
const RANK = {CRITICAL: 0, WARNING: 1, OFFLINE: 2, UNKNOWN: 3, HEALTHY: 4, BLOCKED: 5};
let groupBy = "state";
async function overview() {
  const j = await api("computers"), all = j.computers.map(c => ({...c, s: state(c, j.now)})), wait = all.filter(c => c.s === "WAITING"), list = all.filter(c => c.s !== "WAITING");
  badge(wait.length);
  const count = s => list.filter(c => c.s === s).length, box = [el("div", {cls: "top"}, el("h1", null, "Computers"), list.length > 1 && el("label", {cls: "row"}, el("span", null, "Group by"), (() => { const s = el("select", null, el("option", {value: "state"}, "Status"), el("option", {value: "branch"}, "Branch")); s.value = groupBy; s.onchange = () => { groupBy = s.value; route(true); }; return s; })()))];
  if (wait.length) box.push(el("h2", null, "Waiting to be accepted"), el("div", {cls: "card"}, el("p", {cls: "dim"}, "Accept only computers you know. The code must be the one shown on that computer after the installation."),
    wait.map(c => el("div", {cls: "lim"}, el("div", null, el("b", null, c.name), " ", el("code", null, c.pair), el("div", {cls: "dim small"}, c.os + ", joined " + when(c.joined))),
      me.admin ? el("button", {onclick: act(async () => { await api(`computers/${c.id}/accept`, {}); toast(c.name + " is accepted. Its data arrives with the next check."); route(true); })}, "Accept") : el("span", {cls: "dim"}, "An administrator can accept it"),
      me.admin && el("button", {cls: "plain red", onclick: act(async () => { if (confirm(`Reject ${c.name}?`)) { await api(`computers/${c.id}/remove`, {}); route(true); } })}, "Reject")))));
  if (!list.length) box.push(el("div", {cls: "card"}, el("h3", null, "Add your first computer"), el("p", null, "Install sbha-client on it, and type:"), el("div", {cls: "facts"}, el("span", {cls: "dim"}, "Central server"), el("code", null, location.origin), el("span", {cls: "dim"}, "Organization"), el("code", null, me.organization)), el("p", {cls: "dim"}, "It then appears here and waits until you accept it.")));
  else {
    box.push(el("div", {cls: "tiles"}, [["CRITICAL", "with problems"], ["WARNING", "with warnings"], ["OFFLINE", "offline"], ["HEALTHY", "healthy"]].map(([s, t]) => el("div", {cls: "card"}, el("span", {cls: "st " + s}, t), el("b", null, String(count(s)))))));
    list.sort((a, b) => (groupBy === "branch" ? a.branch.localeCompare(b.branch) : 0) || (RANK[a.s] ?? 9) - (RANK[b.s] ?? 9) || a.name.localeCompare(b.name));
    let last = null; const body = el("tbody");
    for (const c of list) {
      const b = c.brief; if (groupBy === "branch" && c.branch !== last) { last = c.branch; body.append(el("tr", null, el("th", {colspan: "9", scope: "colgroup"}, c.branch || "Without branch"))); }
      const why = c.s === "OFFLINE" ? "" : b.bad.map(x => x.label + ": " + nice(x.value)).join("; ");
      const link = el("a", {href: "#/computer/" + c.id}, c.name);
      body.append(el("tr", {cls: "go", onclick: e => { if (e.target !== link) link.click(); }}, el("td", null, link, groupBy !== "branch" && c.branch && el("div", {cls: "dim small"}, c.branch)), el("td", null, seen(c, j.now)), el("td", null, c.s !== "OFFLINE" && st(c.s)), el("td", {cls: "small"}, why.length > 160 ? why.slice(0, 157) + "…" : why),
        el("td", {cls: "num", "data-l": "Disk health"}, pct(b.health)), el("td", {cls: "num", "data-l": "Disk temp."}, b.temp == null ? "" : n1(b.temp) + " °C"), el("td", {cls: "num", "data-l": "Free"}, size(b.free_gb)), el("td", {cls: "num", "data-l": "CPU"}, b.cpu == null ? "" : Math.round(b.cpu) + "%"), el("td", {cls: "num", "data-l": "Memory"}, b.memory == null ? "" : Math.round(b.memory) + "%")));
    }
    box.push(el("div", {cls: "card wide"}, el("table", {cls: "fold"}, el("thead", null, el("tr", null, el("th", null, "Computer"), el("th", null, "Contact"), el("th", null, "Health"), el("th", null, "Why"), ["Disk health", "Disk temp.", "Least free", "CPU", "Memory"].map(t => el("th", {cls: "num"}, t)))), body)));
  }
  return box;
}

/* ---- graphs: one measurement each, line = average, band = lowest to highest ---- */
const KIND = {disk_health: ["Disk health", "%", 0, 100], disk_temp: ["Disk temperature", "°C"], disk_wear: ["Disk wear", "%", 0, 100], free_gb: ["Free space", "GB", 0], free_percent: ["Free space", "%", 0, 100], cpu: ["CPU average", "%", 0, 100], memory: ["Memory", "%", 0, 100]};
const ORDER = ["disk_health", "disk_temp", "free_percent", "cpu", "memory", "disk_wear", "free_gb"];
let days = 7;
function chart(j, unit, lo0, hi0, name, W) {
  const H = 170, L = 44, B = 22, T = 8, R = 8, P = j.points;
  if (!P.length) return el("p", {cls: "dim"}, "No readings in this time.");
  let lo = Math.min(...P.map(p => p[2])), hi = Math.max(...P.map(p => p[3]));
  if (lo0 != null) lo = Math.min(lo0, lo); if (hi0 != null) hi = Math.max(hi0, hi);
  if (hi - lo < 1) { hi += 1; lo = Math.max(lo - 1, lo0 ?? -1e9); }
  const raw = (hi - lo) / 4, mag = 10 ** Math.floor(Math.log10(raw)), step = [1, 2, 2.5, 5, 10].map(m => m * mag).find(s => s >= raw * .999);
  lo = Math.floor(lo / step) * step; hi = Math.ceil(hi / step) * step;
  const x = t => L + (t - j.from) / (j.to - j.from) * (W - L - R), y = v => T + (hi - v) / (hi - lo) * (H - T - B);
  const g = svg("svg", {viewBox: `0 0 ${W} ${H}`, role: "img", "aria-label": `${name}, last value ${n1(P[P.length - 1][1])} ${unit}`, tabindex: 0});
  for (let v = lo; v <= hi + step / 9; v += step) { g.append(svg("line", {class: "grid", x1: L, x2: W - R, y1: y(v), y2: y(v)})); const t = svg("text", {x: L - 7, y: y(v) + 4, "text-anchor": "end"}); t.textContent = n1(v); g.append(t); }
  const ticks = W < 330 ? 2 : 4;
  for (let i = 0; i <= ticks; i++) { const at = j.from + (j.to - j.from) * i / ticks, t = svg("text", {x: x(at), y: H - 4, "text-anchor": i ? i === ticks ? "end" : "middle" : "start"}); t.textContent = days <= 1 ? new Date(at * 1000).toLocaleTimeString([], {hour: "2-digit", minute: "2-digit"}) : new Date(at * 1000).toLocaleDateString([], {day: "numeric", month: "short", ...(days > 300 ? {year: "2-digit"} : {})}); g.append(t); }
  /* a gap in the readings stays a gap */
  const gap = Math.max(3 * (j.to - j.from) / 400, days > 30 ? 3 * 86400 : 1800), parts = [[]];
  P.forEach((p, i) => { if (i && p[0] - P[i - 1][0] > gap) parts.push([]); parts[parts.length - 1].push(p); });
  for (const s of parts) {
    if (s.length === 1) { g.append(svg("circle", {class: "dot", cx: x(s[0][0]), cy: y(s[0][1]), r: 4})); continue; }
    g.append(svg("path", {class: "band", d: "M" + s.map(p => x(p[0]) + "," + y(p[3])).join("L") + "L" + s.slice().reverse().map(p => x(p[0]) + "," + y(p[2])).join("L") + "Z"}), svg("path", {class: "line", d: "M" + s.map(p => x(p[0]) + "," + y(p[1])).join("L")}));
  }
  const cross = svg("line", {class: "cross", y1: T, y2: H - B, visibility: "hidden"}), dot = svg("circle", {class: "dot", r: 5, visibility: "hidden"}), tip = el("div", {cls: "tip", hidden: true}), box = el("div", {cls: "chart"}, g, tip);
  g.append(cross, dot); let at = P.length - 1;
  const show = i => { at = i; const p = P[i], X = x(p[0]); for (const e of [cross, dot]) e.setAttribute("visibility", "visible"); cross.setAttribute("x1", X); cross.setAttribute("x2", X); dot.setAttribute("cx", X); dot.setAttribute("cy", y(p[1]));
    tip.replaceChildren(el("b", null, n1(p[1]) + " " + unit), days > 30 ? day(p[0]) : when(p[0]), p[3] - p[2] > .05 ? el("div", {cls: "dim"}, `${n1(p[2])} to ${n1(p[3])}`) : ""); tip.hidden = false; const w = box.clientWidth, px = X / W * w; tip.style.left = (px > w / 2 ? px - tip.offsetWidth - 10 : px + 10) + "px"; };
  const hide = () => { tip.hidden = true; for (const e of [cross, dot]) e.setAttribute("visibility", "hidden"); };
  g.onpointermove = e => { const r = g.getBoundingClientRect(), t = j.from + ((e.clientX - r.left) / r.width * W - L) / (W - L - R) * (j.to - j.from); let b = 0; P.forEach((p, i) => { if (Math.abs(p[0] - t) < Math.abs(P[b][0] - t)) b = i; }); show(b); };
  g.onpointerleave = hide; g.onfocus = () => show(at); g.onblur = hide;
  g.onkeydown = e => { const d = {ArrowLeft: -1, ArrowRight: 1}[e.key]; if (d) { e.preventDefault(); show(Math.max(0, Math.min(P.length - 1, at + d))); } };
  return box;
}

/* ---- one computer ---- */
let edits = {};
async function computer(id) {
  const c = await api("computers/" + id), snap = c.snapshot || {checks: [], disks: []}, open = c.events.filter(e => !e.ended).length, s = state({...c, open}, c.now), at = "computers/" + id;
  const disk = k => snap.disks.find(d => (d.own_key || d.serial || d.device) === k);
  const box = [el("p", {cls: "small"}, el("a", {href: "#/"}, "← All computers")), el("div", {cls: "top"}, el("h1", null, c.name), s !== "OFFLINE" && st(s)),
    el("p", {cls: "dim"}, [c.branch, c.os, "SBHA " + c.version, ].filter(Boolean).join(" · "), " · ", seen(c, c.now))];
  const bad = snap.checks.filter(x => x.status === "CRITICAL" || x.status === "WARN").sort((a, b) => (a.status === "WARN") - (b.status === "WARN"));
  if (bad.length) box.push(el("h2", null, "Needs attention"), el("div", {cls: "card wide"}, el("table", {cls: "fold"}, el("tbody", null, bad.map(x => el("tr", null, el("td", null, el("b", null, x.label)), el("td", null, st(x.status)), el("td", null, nice(x.value)), el("td", {cls: "dim"}, nice(x.threshold))))))));
  box.push(el("h2", null, "Disks"), el("div", {cls: "card wide"}, snap.disks.length ? el("table", {cls: "fold"}, el("thead", null, el("tr", null, ["Disk", "Serial", "Health", "Temperature", "Powered on", "Life left"].map((t, i) => el("th", {cls: i > 1 && i < 5 ? "num" : null}, t)))), el("tbody", null, snap.disks.map(d => el("tr", null, el("td", null, el("b", null, d.model || "Unknown model"), el("div", {cls: "dim small"}, [d.kind, size(d.size_gb), (d.drives || []).join(" ")].filter(Boolean).join(", "))), el("td", null, d.serial || ""), el("td", {cls: "num", "data-l": "Health"}, d.health_percent == null ? "unknown" : pct(d.health_percent)), el("td", {cls: "num", "data-l": "Temperature"}, d.temperature_c == null ? "" : n1(d.temperature_c) + " °C"), el("td", {cls: "num", "data-l": "Powered on"}, d.power_on_hours == null ? "" : d.power_on_hours.toLocaleString() + " h"), el("td", {cls: "small"}, d.life_estimate || ""))))) : el("p", {cls: "dim"}, "  No disk data yet.")));
  const series = c.series.filter(x => x.kind !== "free_gb").sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || a.item.localeCompare(b.item));
  if (series.length) {
    const area = el("div", {cls: "charts"}), pick = el("div", {cls: "seg", role: "group", "aria-label": "Time"});
    const draw = () => { area.replaceChildren(...series.map(x => { const [title, unit, lo, hi] = KIND[x.kind], d = disk(x.item), name = title + (x.item ? " – " + (d ? d.model + ((d.drives || []).length ? " (" + d.drives.join(" ") + ")" : "") : x.item) : ""), card = el("div", {cls: "card"}, el("h3", null, name, " ", el("span", {cls: "dim"}, "(" + unit + ")")));
      api(`history/${x.id}?days=${days}`).then(j => card.append(chart(j, unit, lo, hi, name, Math.max(240, card.clientWidth - 36)), el("details", null, el("summary", {cls: "small"}, "Table"), el("div", {cls: "scroll"}, el("table", null, el("thead", null, el("tr", null, ["Time", "Average", "Lowest", "Highest"].map((t, i) => el("th", {cls: i ? "num" : null}, t)))), el("tbody", null, j.points.slice().reverse().map(p => el("tr", null, el("td", null, days > 30 ? day(p[0]) : when(p[0])), p.slice(1).map(v => el("td", {cls: "num"}, String(n1(v))))))))))), e => card.append(note(e.message))); return card; }));
      [...pick.children].forEach(b => b.setAttribute("aria-pressed", b.value == days)); };
    pick.append(...[[1, "Day"], [7, "Week"], [30, "Month"], [365, "Year"], [731, "2 years"]].map(([d, t]) => el("button", {type: "button", value: String(d), onclick: () => { days = d; draw(); }}, t)));
    box.push(el("div", {cls: "top"}, el("h2", null, "History"), pick), area); draw();
  }
  if (snap.checks.length) { const groups = [...new Set(snap.checks.map(x => x.group))]; box.push(el("h2", null, "All checks"), el("div", {cls: "card wide"}, el("table", {cls: "fold"}, groups.map(g => el("tbody", null, el("tr", null, el("th", {colspan: "4", scope: "colgroup"}, g)), snap.checks.filter(x => x.group === g).map(x => el("tr", null, el("td", null, x.label), el("td", null, st(x.status)), el("td", null, nice(x.value)), el("td", {cls: "dim"}, x.status !== "UNKNOWN" && /\d/.test(x.threshold || "") ? nice(x.threshold) : ""))))))));}
  if (me.admin) box.push(...limits(c, at));
  if (c.events.length) box.push(el("h2", null, "Problems so far"), eventTable(c.events, c.now, true));
  if (me.admin) box.push(el("h2", null, "This computer"), el("div", {cls: "card"}, form([field("Branch or location, for grouping", {name: "branch", value: c.branch, required: false, maxLength: 80})], "Save", async v => { await api(at, v); toast("Saved."); route(true); }),
    el("p", {cls: "row"}, el("button", {cls: "plain", onclick: act(async () => { if (c.blocked || confirm(`Block ${c.name}? Its reports are refused until you allow it again.`)) { await api(at, {blocked: !c.blocked}); route(true); } })}, c.blocked ? "Allow again" : "Block"),
      el("button", {cls: "plain red", onclick: act(async () => { if (prompt(`This removes ${c.name} and all of its history for ever. Type the name of the computer to continue.`) === c.name) { await api(at + "/remove", {}); toast(c.name + " is removed."); location.hash = "#/"; } })}, "Remove with all history"))));
  return box;
}

function limits(c, at) {
  const L = c.limits; if (!L || !L.shared) return [];
  const head = el("h2", null, "Limits and checks");
  if (!c.remote_ok) return [head, el("div", {cls: "card"}, "This computer does not accept changes from here. That can be switched on in its own web page.")];
  const wait = {}; c.changes.filter(x => x.state === "waiting").forEach(x => wait[x.item + "|" + x.key] = x);
  edits = {}; const save = el("div", {cls: "row", hidden: true}), text = el("span");
  const put = (item, key, old, v, box) => { const k = item + "|" + key; if (v === old) delete edits[k]; else edits[k] = {item, key, value: v}; box.classList.toggle("dirty", v !== old); const n = Object.keys(edits).length; save.hidden = !n; text.textContent = n + (n === 1 ? " change" : " changes"); };
  const control = (item, key, f) => {
    const w = wait[item + "|" + key], mark = w && el("span", {cls: "dim small"}, `waiting: ${w.value || "shared"} `, el("button", {type: "button", cls: "plain", onclick: act(async () => { await api(`changes/${w.id}/cancel`, {}); route(true); })}, "Cancel"));
    if (f.kind === "bool") { const x = el("input", {type: "checkbox", checked: f.value === "yes", "aria-label": f.label}); x.onchange = () => put(item, key, f.value, x.checked ? "yes" : "no", x); return [mark, x]; }
    const x = el("input", {type: "number", step: "any", min: "0", max: f.max == null ? null : String(f.max), value: f.value, placeholder: f.shared || "", "aria-label": f.label}); x.oninput = () => { if (x.checkValidity()) put(item, key, f.value, x.value, x); }; return [mark, x, f.unit && el("span", {cls: "dim"}, f.unit === "C" ? "°C" : f.unit)];
  };
  save.append(text, el("button", {onclick: act(async () => { await api(at + "/limits", {changes: Object.values(edits)}); edits = {}; toast("Sent. The computer takes it over at its next check."); route(true); })}, "Send to the computer"), el("button", {cls: "plain", onclick: () => { edits = {}; route(true); }}, "Discard"));
  const shared = L.shared.map(f => el("div", {cls: "lim"}, el("span", null, f.label), el("span"), el("span", {cls: "v"}, control("", f.path, f))));
  const own = (L.components || []).map(k => el("details", null, el("summary", null, k.title + " – " + k.label), (k.numbers || []).map(q => el("div", {cls: "lim"}, el("span", null, q.label), el("span", {cls: "dim small"}, "empty = shared: " + q.shared), el("span", {cls: "v"}, control(k.id, q.key, {...q, kind: "number"})))), el("div", {cls: "lim"}, el("span", null, "Check it"), el("span"), el("span", {cls: "v"}, control(k.id, "check", {kind: "bool", value: k.check ? "yes" : "no", label: "Check " + k.title}))), el("div", {cls: "lim"}, el("span", null, "Only warn, never alert"), el("span"), el("span", {cls: "v"}, control(k.id, "only_warn", {kind: "bool", value: k.only_warn ? "yes" : "no", label: "Only warn " + k.title})))));
  const said = {waiting: "waiting", done: "taken over", refused: "refused", replaced: "replaced by a newer one", cancelled: "cancelled"};
  return [head, el("div", {cls: "card"}, save, el("details", null, el("summary", null, "Shared limits"), shared), own, c.changes.length > 0 && el("details", null, el("summary", null, "Who changed what"), c.changes.map(x => el("p", {cls: "small"}, `${when(x.created)} ${x.who}: ${x.label} = ${x.value || "shared"}, ${said[x.state]}${x.error ? ": " + x.error : ""}`))))];
}

/* ---- disks, problems ---- */
async function disks() {
  const j = await api("disks"), now = j.disks.filter(d => d.present), gone = j.disks.filter(d => !d.present);
  const table = (l, old) => el("div", {cls: "card wide"}, el("table", {cls: "fold"}, el("thead", null, el("tr", null, ["Disk", "Serial", "Computer", "Health", "Temp.", "Wear", "Powered on", old ? "Last seen" : "First seen"].map((t, i) => el("th", {cls: i > 2 && i < 7 ? "num" : null}, t)))), el("tbody", null, l.map(d => el("tr", null, el("td", null, el("b", null, d.model || "Unknown model"), el("div", {cls: "dim small"}, [d.kind, size(d.size_gb)].filter(Boolean).join(", "))), el("td", null, d.serial), el("td", null, el("a", {href: "#/computer/" + d.computer}, d.computer_name), d.branch && el("div", {cls: "dim small"}, d.branch)), el("td", {cls: "num", "data-l": "Health"}, d.health == null ? "unknown" : pct(d.health)), el("td", {cls: "num", "data-l": "Temp."}, d.temp == null ? "" : n1(d.temp) + " °C"), el("td", {cls: "num", "data-l": "Wear"}, pct(d.wear)), el("td", {cls: "num", "data-l": "Powered on"}, d.hours == null ? "" : d.hours < 8760 ? d.hours.toLocaleString() + " h" : n1(d.hours / 8760) + " years"), el("td", null, day(old ? d.last_seen : d.first_seen)))))));
  return [el("div", {cls: "top"}, el("h1", null, "Disks"), el("span", {cls: "dim"}, `${now.length} in use, worst health first`)), now.length ? table(now) : el("div", {cls: "card dim"}, "No disks yet."), gone.length > 0 && [el("h2", null, "No longer in that computer"), table(gone, true)]];
}
function eventTable(list, now, one) { return el("div", {cls: "card wide"}, el("table", {cls: "fold"}, el("thead", null, el("tr", null, [!one && "Computer", "Problem", "Began", "Lasted"].filter(Boolean).map(t => el("th", null, t)))), el("tbody", null, list.map(e => el("tr", null, !one && el("td", null, el("a", {href: "#/computer/" + e.computer}, e.computer_name), e.branch && el("div", {cls: "dim small"}, e.branch)), el("td", null, nice(e.text)), el("td", null, when(e.started)), el("td", null, e.ended ? span(e.ended - e.started) : el("span", {cls: "st CRITICAL"}, "Open, " + span(now - e.started)))))))); }
async function events() { const j = await api("events"); return [el("div", {cls: "top"}, el("h1", null, "Problems")), j.events.length ? eventTable(j.events, j.now) : el("div", {cls: "card"}, "No problems so far.")]; }

/* ---- organization, account, super admin ---- */
async function organization() {
  const o = await api("organization"), box = [el("div", {cls: "top"}, el("h1", null, "Organization"))], again = () => route(true);
  box.push(el("div", {cls: "card"}, el("h3", null, "Add a computer"), el("p", null, "Install sbha-client and type:"), el("div", {cls: "facts"}, el("span", {cls: "dim"}, "Central server"), el("code", null, o.server), el("span", {cls: "dim"}, "Organization"), el("code", null, o.name)), el("p", {cls: "dim"}, "The computer then waits on the Computers page until an administrator accepts it.")));
  const people = el("div", {cls: "card"}, el("h3", null, "People"), o.users.map(u => el("div", {cls: "lim"}, el("div", null, el("b", null, u.name), el("div", {cls: "dim small"}, u.email + (u.email_alerts ? ", gets alerts" : ""))),
    me.admin && u.id !== me.id ? (() => { const s = el("select", {"aria-label": "Role of " + u.name}, el("option", {value: "1"}, "Administrator"), el("option", {value: ""}, "Only looks")); s.value = u.admin ? "1" : ""; s.onchange = act(async () => { await api("users/" + u.id, {admin: !!s.value}); toast("Saved."); }); return s; })() : el("span", null, u.admin ? "Administrator" : "Only looks"),
    me.admin && u.id !== me.id && el("button", {cls: "plain red", onclick: act(async () => { if (confirm(`Remove ${u.name}?`)) { await api("users/" + u.id, {remove: true}); again(); } })}, "Remove"))));
  if (me.admin) people.append(el("h3", null, " Invite somebody"), form([mailField(), el("label", {cls: "chk"}, el("input", {type: "checkbox", name: "admin"}), el("span", null, "Administrator: may accept computers and change settings"))], "Invite", async (v, f) => { toast(sent(await api("invite", v)).replace("Please open", "They open").replace("just sent", "just sent them")); f.reset(); }));
  const right = el("div");
  if (me.admin) {
    right.append(el("div", {cls: "card"}, el("h3", null, "Settings"), form([field("Name (typed when installing the client)", {name: "name", value: o.name, maxLength: 80}), field("Alert when a computer is silent for (hours)", {name: "silence_hours", type: "number", min: "1", max: "720", value: String(o.silence_hours)}), field("Webhook for alerts (optional, https://)", {name: "webhook_url", type: "url", value: o.webhook_url, required: false})], "Save", async v => { await api("organization", {...v, silence_hours: +v.silence_hours}); me = await api("me"); toast("Saved."); again(); }),
      o.webhook_secret && el("p", {cls: "small dim"}, "Each webhook is signed: X-SBHA-Signature is the HMAC-SHA256 of the body with ", el("code", null, o.webhook_secret))));
    const tg = el("div", {cls: "card"}, el("h3", null, "Telegram"), o.telegram.map(t => el("div", {cls: "lim"}, el("b", null, t.title), el("span"), el("button", {cls: "plain red", onclick: act(async () => { await api(`telegram/${t.id}/remove`, {}); again(); })}, "Remove"))));
    if (o.telegram_ready) tg.append(el("button", {cls: "plain", onclick: act(async () => { const l = await api("telegram/link", {}); tg.append(el("p", null, "Open one of these within an hour and press Start: ", el("a", {href: l.link, target: "_blank", rel: "noopener"}, "for yourself"), " or ", el("a", {href: l.group_link, target: "_blank", rel: "noopener"}, "for a group"), ". Then reload this page.")); })}, "Connect a chat")); else tg.append(el("p", {cls: "dim"}, "Not available on this server."));
    right.append(tg, el("div", {cls: "card"}, el("h3", null, "Try it"), !o.mail_ready && el("p", {cls: "dim"}, "Email is not set up on this server yet."), el("button", {cls: "plain", onclick: act(async () => { const r = await api("test-alert", {}); toast(`Test alert on its way to ${r.sent} ${r.sent === 1 ? "receiver" : "receivers"}.`); })}, "Send a test alert")));
  }
  box.push(el("div", {cls: "two"}, people, right)); return box;
}
function account() {
  const alerts = el("input", {type: "checkbox", checked: me.email_alerts}); alerts.onchange = act(async () => { await api("my-alerts", {on: alerts.checked}); me.email_alerts = alerts.checked; toast("Saved."); });
  return [el("div", {cls: "top"}, el("h1", null, me.name), el("span", {cls: "dim"}, me.email)), !me.super && el("div", {cls: "card"}, el("label", {cls: "chk"}, alerts, el("span", null, "Send me alerts by email"))),
    el("div", {cls: "card"}, el("h3", null, "Change password"), form([field("Present password", {name: "old", type: "password", autocomplete: "current-password"}), newPw("New password (at least 10 characters)")], "Change", async (v, f) => { await api("password", v); f.reset(); toast("Your password is changed. Other devices are signed out."); }))];
}
async function superPage() {
  const s = await api("super"), e = s.email, sum = k => s.organizations.reduce((a, o) => a + o[k], 0), sw = el("input", {type: "checkbox", checked: s.signup});
  sw.onchange = act(async () => { await api("super/signup", {on: sw.checked}); toast(sw.checked ? "Everybody can now create an organization." : "Signup is off."); });
  const sec = el("select", {name: "security"}, el("option", {value: "tls"}, "TLS (usually port 465)"), el("option", {value: "starttls"}, "STARTTLS (usually port 587)"), el("option", {value: "none"}, "None (only inside your own network)")); sec.value = e.security || "tls";
  const cols = [["users", "People"], ["computers", "Computers"], ["online", "Online"], ["problems", "With problems"], ["waiting", "Waiting"], ["disks", "Disks"]];
  return [el("div", {cls: "top"}, el("h1", null, "Server"), el("span", {cls: "dim"}, "SBHA server " + info.version)),
    el("div", {cls: "tiles"}, [["organizations", s.organizations.length], ["computers", sum("computers")], ["disks", sum("disks")], ["MB of data", Math.round(s.database_bytes / 1e6)]].map(([t, n]) => el("div", {cls: "card"}, el("b", null, n.toLocaleString()), t))),
    el("h2", null, "Organizations"), el("div", {cls: "card wide"}, s.organizations.length ? el("table", {cls: "fold"}, el("thead", null, el("tr", null, el("th", null, "Name"), cols.map(c => el("th", {cls: "num"}, c[1])), el("th", null, "Created"), el("th", null, "Last report"))), el("tbody", null, s.organizations.map(o => el("tr", null, el("td", null, el("b", null, o.name)), cols.map(c => el("td", {cls: "num", "data-l": c[1]}, String(o[c[0]]))), el("td", {"data-l": "Created"}, day(o.created)), el("td", {"data-l": "Last report"}, o.last_report ? when(o.last_report) : "never"))))) : el("p", {cls: "dim"}, "None yet.")),
    el("div", {cls: "two"}, el("div", {cls: "card"}, el("h3", null, "Signup"), el("label", {cls: "chk"}, sw, el("span", null, "Anybody can create an organization on this server"))),
      el("div", {cls: "card"}, el("h3", null, "Email"), s.mail_problem && note("Last problem: " + s.mail_problem), form([field("Mail server (empty = no email)", {name: "host", value: e.host, required: false, placeholder: "smtp.example.com"}), field("Port", {name: "port", type: "number", min: "1", max: "65535", value: String(e.port || 465)}), el("label", null, el("span", null, "Encryption"), sec), field("User name", {name: "user", value: e.user, required: false, autocomplete: "off"}), field(e.has_password ? "Password (saved; type to replace)" : "Password", {name: "password", type: "password", required: false, autocomplete: "new-password"}), field("Sender", {name: "from", value: e.from, required: false, placeholder: "SBHA <alerts@example.com>"})], "Save", async v => { await api("super/email", {...v, port: +v.port}); toast("Saved."); route(true); }),
        e.host && el("button", {cls: "plain", onclick: act(async () => { const r = await api("super/test-email", {}); toast("Sent to " + r.to + "."); })}, "Send a test message to me")))];
}

/* ---- frame ---- */
let waiting = 0;
function badge(n) { waiting = n; document.querySelectorAll('#nav a[href="#/"],#dock a[href="#/"]').forEach(a => { a.querySelector(".n")?.remove(); if (n) a.append(el("span", {cls: "n", title: n + " waiting to be accepted"}, String(n))); }); }
async function route(keep) {
  const my = ++ticket; clearTimeout(timer);
  const [page, arg] = location.hash.replace(/^#\/?/, "").split("/");
  try {
    if (GATES[page] || !me) { $("head").hidden = true; document.body.className = ""; if (page === "login" && me) { location.hash = "#/"; return; } main.replaceChildren((GATES[page] || GATES.login)(arg)); document.title = "SBHA"; if (!keep) main.querySelector("input")?.focus(); return; }
    const pages = me.super ? {"": superPage, account} : {"": overview, computer, disks, events, organization, account};
    const f = pages[page] || pages[""], links = me.super ? [["", "Server"]] : [["", "Computers"], ["disks", "Disks"], ["events", "Problems"], ["organization", "Organization"]];
    $("head").hidden = false; document.body.className = "app"; $("org").textContent = $("org2").textContent = me.super ? "SBHA" : me.organization; $("ver").textContent = "SBHA server " + info.version;
    const link = (h, t, text) => el("a", {href: "#/" + h, title: text ? null : t, "aria-label": text ? null : t, "aria-current": h === page || (h === "" && page === "computer") ? "page" : null}, icon(h), text && t);
    $("nav").replaceChildren(...links.map(([h, t]) => el("li", null, link(h, t, true)))); $("dock").replaceChildren(...links.map(([h, t]) => link(h, t)), el("button", {"aria-label": "Menu", onclick: () => $("menu").showPopover()}, icon("menu")));
    $("who").replaceChildren(icon("account"), me.name); $("who").toggleAttribute("aria-current", page === "account"); $("out").replaceChildren(icon("out"), "Sign out"); if (!me.super) badge(waiting);
    if ($("menu").matches(":popover-open")) $("menu").hidePopover();
    const box = await f(arg); if (my !== ticket) return;
    main.replaceChildren(...[box].flat(9).filter(Boolean)); document.title = (main.querySelector("h1")?.textContent || "SBHA") + " - SBHA"; if (!keep) scrollTo(0, 0);
    if (f === overview || f === events) timer = setTimeout(() => document.hidden ? route.later = true : route(true), 60000);
  } catch (e) { if (my !== ticket) return; if (e.code === 401) { me = null; route(); } else main.replaceChildren(note(e.message), el("button", {onclick: () => route()}, "Try again")); }
}
document.onvisibilitychange = () => { if (!document.hidden && route.later) { route.later = false; route(true); } };
$("out").onclick = async () => { try { await api("logout", {}); } catch (e) {} me = null; location.hash = "#/login"; route(); };
onhashchange = () => { edits = {}; route(); };
onbeforeunload = () => Object.keys(edits).length ? "" : undefined;
(async () => { try { info = await api("info"); } catch (e) { main.replaceChildren(note(e.message)); return; } try { me = await api("me"); } catch (e) {} route(); })();

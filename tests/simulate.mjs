// Fills a TEST server with two organizations and simulated computers.
// node tests/simulate.mjs http://127.0.0.1:18080 <container name>
// Reads the links from the container log, so email must not be set up.
import { execFileSync } from "node:child_process";
const [base, box] = process.argv.slice(2), PW = "only for testing";
const log = () => execFileSync("docker", ["logs", box], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
const last = kind => log().split(`/#/${kind}/`).pop().split(/\s/)[0];
async function call(path, body, { cookie = "", key = "" } = {}) {
  const r = await fetch(base + "/api/" + path, { method: body ? "POST" : "GET", headers: { "X-SBHA": "1", cookie, ...(key && { authorization: "Bearer " + key }) }, body: body && JSON.stringify(body) });
  const j = await r.json(); if (!r.ok) throw Error(`${path}: ${r.status} ${j.error}`);
  return Object.assign(j, { cookie: r.headers.get("set-cookie")?.split(";")[0] });
}
const boss = (await call("setup", { token: last("setup"), name: "Server Boss", email: "boss@example.com", password: PW })).cookie;
await call("super/signup", { on: true }, { cookie: boss });
const now = Math.floor(Date.now() / 1000), DAY = 86400;
const check = (id, group, label, status, value, threshold) => ({ id, group, label, status, value, threshold });
async function organization(name, email, list) {
  await call("register", { organization: name, name: "Test Admin", email, password: PW });
  await new Promise(r => setTimeout(r, 300));
  const cookie = (await call("confirm", { token: last("confirm") })).cookie;
  await Promise.all(list.map(async (c, i) => {
    const { key } = await call("v1/join", { organization: name, name: c.name, os: c.os, version: "0.2.0" });
    if (c.waiting) return;
    const id = (await call("computers", null, { cookie })).computers.find(x => x.name === c.name).id;
    await call(`computers/${id}/accept`, {}, { cookie });
    if (c.branch) await call(`computers/${id}`, { branch: c.branch }, { cookie });
    const serial = `TEST${1000 + i}`, m = (t, k) => [["cpu", "", 18 + 12 * Math.sin(t / 9000 + i) + Math.random() * 9], ["memory", "", 52 + 8 * Math.sin(t / 30000)], ["disk_health", serial, Math.max(3, c.health + (now - t) / DAY / 15)], ["disk_temp", serial, c.temp + 3 * Math.sin(t / 13000) + Math.random()], ["free_percent", "C:", 34 + (now - t) / DAY / 3]];
    const all = []; let seq = 0;
    for (let t = now - 29 * DAY; t <= now - (c.off || 0); t += 1800) if (Math.abs(now - t - 12 * DAY) > DAY) all.push({ seq: ++seq, at: t, verdict: "HEALTHY", down: {}, m: m(t) });
    all.at(-1).down = c.down || {}; all.at(-1).verdict = c.down ? "CRITICAL" : c.warn ? "WARNING" : "HEALTHY";
    const disk = { index: 0, serial, own_key: serial, model: c.model, kind: c.hdd ? "HDD" : "SSD", size_gb: c.hdd ? 4000 : 512, drives: ["C:"], device: "/dev/sda", health_percent: c.health, temperature_c: c.temp, wear_percent: c.hdd ? null : 100 - c.health, power_on_hours: 9000 + 700 * i, life_estimate: c.health > 50 ? "more than 1000 days" : "weeks" };
    const snapshot = { at: now, verdict: all.at(-1).verdict, cpu: 22, memory: 57, free_gb: 34.4, disks: [disk], checks: [
      check("disk_health", "Hard disks", "Hard disk health", c.down ? "CRITICAL" : "OK", c.down ? `Disk0 ${c.model}: health ${c.health}%` : `Disk0 ${c.health}%`, "warn below 50%, alert below 20%"),
      check("disk_temp", "Hard disks", "Hard disk temperature", c.warn ? "WARN" : "OK", `Disk0 ${c.temp}C`, "warn from 50C, alert from 60C"),
      check("cpu", "Performance", "CPU average", "OK", "22%", "warn from 80%"), check("antivirus", "Security", "Antivirus", "OK", "Test Antivirus: on", "")] };
    const shared = [["disk_health.warn_percent", "Warn below health (%)", "50"], ["disk_temp.warn_c", "Warn from temperature (C)", "50"], ["cpu.warn_percent", "Warn at CPU (%)", "80"]].map(([path, label, value]) => ({ path, label, value, kind: "int" }));
    const limits = { shared: [...shared, { path: "memory.enabled", label: "Watch memory", value: "yes", kind: "bool" }], components: [{ id: "disk:" + serial, title: "Disk0", label: c.model, check: true, only_warn: false, numbers: [{ key: "warn", label: "Warn below health", unit: "%", value: "", shared: "50" }, { key: "temp_warn", label: "Warn from temperature", unit: "C", value: "45", shared: "50" }] }] };
    for (let n = 0; n < all.length; n += 200) {
      const end = n + 200 >= all.length;
      if (end && c.off) await call("v1/report", { v: 1, version: "0.2.0", os: c.os, name: c.name, sent_at: now, interval: 300, stream: "a", remote_limits: true, readings: all.slice(n), now: snapshot, limits }, { key });
      else await call("v1/report", { v: 1, version: "0.2.0", os: c.os, name: c.name, sent_at: now, interval: 300, stream: "a", remote_limits: true, readings: all.slice(n, n + 200), ...(end && { now: snapshot, limits }) }, { key });
    }
  }));
}
await organization("Example Traders", "admin@example.com", [
  { name: "ACCOUNTS-01", os: "Windows 11 Pro", branch: "Head office", model: "Example NVMe 512", health: 96, temp: 41 },
  { name: "ACCOUNTS-02", os: "Windows 10 Pro", branch: "Head office", model: "Example NVMe 512", health: 71, temp: 52, warn: true },
  { name: "SERVER", os: "Windows Server 2022", branch: "Head office", model: "Example Barracuda 4TB", hdd: true, health: 14, temp: 44, down: { "disk:TEST1002": "Hard disk health: Disk0 Example Barracuda 4TB 14%" } },
  { name: "backup", os: "Debian 13", branch: "Warehouse", model: "Example Red 4TB", hdd: true, health: 88, temp: 37 },
  { name: "MacBook of the design team with a rather long name", os: "macOS 26", branch: "", model: "Example SSD", health: 99, temp: 33 },
  { name: "NEW-PC", os: "Windows 11 Pro", waiting: true }]);
await organization("Other Company", "other@example.com", [{ name: "OTHER-PC", os: "Windows 11", model: "Other disk", health: 90, temp: 40 }]);
console.log("ready: admin@example.com, other@example.com and boss@example.com");

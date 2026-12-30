# Data format between sbha-client and sbha-server (version 1)

JSON over HTTPS. The client always starts the connection; the server can never
reach into a computer. Unknown fields are ignored by both sides.

## Joining: `POST /api/v1/join`

    {"organization": "Acme Stores", "name": "Counter 1", "os": "...", "version": "..."}
    -> {"organization": "Acme Stores", "key": "<secret of this computer>", "pair": "4F2A-9C01"}

404 when no organization has this name. The key is shown once; the server only
keeps its SHA-256. Knowing the name is not enough to get in: the computer waits
until an administrator of the organization accepts it. `pair` is shown on both
sides so that the right one is accepted. Until then reports are answered with
`{"ok": true, "waiting": true}` and nothing in them is stored; the client keeps
its readings.

## Reporting: `POST /api/v1/report`

Header `Authorization: Bearer <key>`. At most 2 MB and 200 readings per request.

| Field | Meaning |
|---|---|
| `v` | 1 |
| `version`, `os`, `name` | of the client |
| `sent_at` | client clock, Unix seconds; the server corrects a wrong clock with it |
| `interval` | seconds between checks |
| `quiet` | true: outside active hours, hold alerts back |
| `stream` | random name of the client's numbering; changes when its state is lost |
| `readings` | oldest first: `{seq, at, verdict, down: {check id: text}, m: [[kind, item, value]]}` |
| `now` | full latest result: `at, verdict, checks, disks, cpus, volumes, cpu, memory` |
| `limits` | present limits: `{shared: [...], components: [...]}` |
| `remote_limits` | whether this computer accepts limit changes from the server |
| `applied` | results of earlier changes: `{id, ok, error}` |

`seq` grows by one per reading. The server ignores numbers it already has, so
a report can safely be sent again after a lost answer.

Kinds in `m`: `cpu`, `memory` (item empty), `disk_health`, `disk_temp`,
`disk_wear` (item = disk key), `free_gb`, `free_percent` (item = drive).

    -> {"ok": true, "changes": [{"id": 5, "item": "disk:S123", "key": "alert", "value": "30"}]}

`item` is empty for a shared setting; `key` is then its path, for example
`disk_health.critical_percent`. An empty `value` returns to the shared limit.
**The client decides what it accepts**: only warning and alert limits
and switching single checks on or off, and only while remote changes are
allowed on that computer. Never commands, passwords, addresses or paths. A change is repeated
until its result arrives in `applied`.

## Errors

`{"error": "text for people"}` with 400 (not understood), 401 (key not known),
403 (blocked), 413, 429 (too often), 5xx (try again later).

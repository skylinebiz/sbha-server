# sbha-server

Central server for the SkylineBiz Health Agent. Many organizations can use one server; each sees
only its own computers. The program for the computers is
[sbha-client](https://github.com/skylinebiz/sbha-client).

- All computers on one page, worst first, with the reason
- Graphs of disk health, temperature, free space, CPU and memory for up to two years
- Alerts by email, Telegram and webhook, also when a computer goes silent
- Limits changed from here; each computer decides itself what it accepts
- A list of all disks, with those that were removed or moved
- A super admin who switches signup on and off, sets up email, and sees **numbers only**: no
  computer names, serial numbers or readings

## Start

On a Linux server with Docker, whose domain name points to it, with ports 80 and 443 open:

    git clone https://github.com/skylinebiz/sbha-server && cd sbha-server
    cp .env.example .env       # and write your domain name into it
    docker compose up -d --build
    docker compose logs sbha   # shows the link that creates the super admin

As super admin, enter the mail server and switch signup on. Then sign out, create your
organization, and install sbha-client on a computer with the name of the organization. The computer
waits on the Computers page until an administrator accepts it: compare the code shown there with the
one shown on the computer.

Without a mail server everything works too, but links (confirm, new password, invitation) are only
written to the log.

Update: `git pull && docker compose up -d --build`. Backup, while it runs:

    docker compose exec sbha sbha-server backup /data/backup.db
    docker compose cp sbha:/data/backup.db .

The backup contains the password of the mail server, so keep it safe.

## Settings

| Variable | Meaning |
|---|---|
| `SBHA_PUBLIC_URL` | Address people use, for example `https://sbha.example.com` (required) |
| `SBHA_TRUST_PROXY` | `yes` only behind your own proxy, which must set `X-Forwarded-For` |
| `SBHA_MAX_COMPUTERS` | Most computers per organization, 500 |
| `SBHA_TELEGRAM_TOKEN` | Bot for Telegram alerts |
| `SBHA_DATABASE`, `SBHA_BIND` | `/data/sbha.db`, `0.0.0.0:8080` |

## Development

    docker run --rm -v "$PWD:/src" -w /src rust:1-alpine sh -c 'apk add musl-dev && cargo test'

`tests/simulate.mjs` fills a test server with invented computers. What clients send is described in
[PROTOCOL.md](PROTOCOL.md). Readings are kept for 30 days, daily lowest, highest and average for two
years.

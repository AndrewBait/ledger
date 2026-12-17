# Ledger — double-entry transaction engine

A local laboratory for studying contention, idempotency and accounting invariants. Every unit is simulated. Opening a test wallet with funds creates a balancing entry against a private technical account. There is no connection to a bank or payment network.

![Ledger console](preview.png)

## Run locally

This folder contains the Rust service, PostgreSQL migrations, React UI, local session gateway and tests. Use macOS or Linux with Rustup, Node 26 LTS, npm, OpenSSL, curl and PostgreSQL 17 client and server tools in PATH. Run as a regular user.

```sh
./run.sh
```

Open [the dashboard](http://127.0.0.1:8332/ledger/) and enter the key in `.local/session`. The [API explorer](http://127.0.0.1:8332/ledger/docs) uses the same session. The UI listens on loopback port 8332, the Rust API on 8132 and a dedicated PostgreSQL cluster on 55532. The launcher applies migrations and keeps local data in `.local/pg`. Press Ctrl+C to stop. Use `./run.sh run` to reuse the last build. Keep `.local` private. This gateway is intended for local demos only.

Run `./run.sh test` while the demo is stopped to run the Rust suites against a separate test database. Use `./run.sh stress` for the opt-in stress test. For just the frontend build, run `npm ci && npm run build`. The API key used for direct loopback calls is in `.local/key`.

The demo seeds two BRL wallets. Outbox entries are stored locally. A separate Relay publisher is optional and disabled in this mode. For a custom integration, start the binary directly with `DATABASE_URL`, `API_KEY`, `RELAY_PORT` and `RELAY_API_KEY`.

## Try the demo

1. Reserve BRL 200 from Aurora to Atlas. Available funds decrease immediately. Posted balances stay unchanged.
2. Capture the hold. The journal now shows one debit and one credit, with BRL 800 and BRL 700 posted respectively on a fresh demo.
3. Reverse the capture. The original entries remain intact. Verify the compensating transaction and the reconciliation indicator.
4. In integrated mode only, follow the event ID in Relay. Ledger's delivered flag means Relay accepted the message. Final webhook receipt is tracked in Relay.

```text
Request → durable idempotency record → ordered wallet locks
                                     → debit + credit + projections + outbox
                                     → commit → HTTP response

Outbox → short lease → Relay accepts event → mark published
```

## API

All /v1 routes and /metrics require a bearer token. Each POST requires an Idempotency-Key of 1–128 ASCII characters. A replay returns the same decision. Changing the payload under that key produces 409. Amounts are integer minor units with a maximum of 9,007,199,254,740,991. BRL, USD and EUR wallets never exchange currencies.

| Route | Contract |
|---|---|
| GET /v1/accounts | Wallets with posted, reserved and available amounts |
| POST /v1/accounts | name, currency and optional opening_minor |
| POST /v1/transfers or /v1/holds | from_id, to_id, currency, amount_minor |
| POST /v1/holds/{id}/capture or /release | Finalize an active hold exactly once |
| POST /v1/transfers/{id}/reversals | Full compensating transfer, subject to available funds |
| GET /v1/transfers or /v1/holds | Latest 100 postings excluding opening balances, or all holds |
| GET /v1/accounts/{id}/entries?before=seq | Descending journal, 50 rows per page |
| GET /v1/reconciliation | Compare the immutable journal and active holds to balance projections in one snapshot |

The application has a single local owner. All monetary mutations commit atomically, including outbox writes. The publisher retries unacknowledged events with capped exponential delay. The ledger and receiver can observe an event more than once, so consumers must deduplicate by event ID. The console blocks writes if reconciliation reports drift. A database owner can override triggers, so this demonstration does not provide an independently tamper-proof audit log.

## Additional tests

Run `node --test qa/money.test.mjs` for exact decimal conversion. With the gateway running and Chrome installed, run `LEDGER_UI_PORT=8332 node qa/console.mjs` for the mobile contract test. The isolated load tool `qa/http_10k.py` requires a separate local `TEST_DATABASE_URL` pointing to a database named `ledger_test`.

[Architecture decisions](ARQUITETURA.md) · [Test plan](TESTES.md) · [Local results](RESULTADOS.md)

## Continuous integration

[GitHub Actions](.github/workflows/ci.yml) builds the dashboard, checks the gateway syntax and runs rustfmt, Clippy and the Rust test suite with a disposable PostgreSQL 17 database on pushes to `main` and pull requests.

"""Disposable local PostgreSQL schema. 64 persistent HTTP clients, 10,000 operations."""
import concurrent.futures
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import threading
import time
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[1]
CLIENTS = 64
REQUESTS = 10000
PAIRS = int(os.getenv("LEDGER_PAIRS", "1"))
if PAIRS not in (1, 8) or not __debug__:
    raise SystemExit("Use LEDGER_PAIRS=1 or 8, without python -O")


def main():
    url = os.environ["TEST_DATABASE_URL"]
    db = urlparse(url)
    if db.hostname != "127.0.0.1" or db.path != "/ledger_test" or db.query:
        raise ValueError("Expected dedicated local ledger_test URL")
    schema = "stress_" + secrets.token_hex(10)
    env = dict(os.environ, PGHOST=db.hostname, PGPORT=str(db.port),
               PGUSER=db.username, PGDATABASE="ledger_test", PGPASSWORD=db.password)

    def query(sql):
        return subprocess.check_output(["psql", "-XqtA", "-v", "ON_ERROR_STOP=1", "-c", sql],
                                       env=env, text=True).strip()

    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    key = secrets.token_hex(32)
    headers = {"Authorization": "Bearer " + key, "Content-Type": "application/json"}
    server_env = dict(os.environ, LEDGER_PORT=str(port), API_KEY=key, SEED_DEMO="0",
                      DATABASE_URL=url + "?options=-csearch_path%3D" + schema)
    server_env.pop("RELAY_API_KEY", None)
    query("CREATE SCHEMA " + schema)
    try:
        with subprocess.Popen([ROOT / "target/debug/ledger"], env=server_env,
                              stdout=subprocess.DEVNULL) as proc:
            try:
                run(proc, port, headers)
                evidence = query(f"""
                    SET search_path={schema};
                    SELECT (SELECT count(*) FROM entries e JOIN transactions t ON e.transfer_id=t.id
                               WHERE kind='transfer'),
                           (SELECT count(*) FROM outbox),
                           (SELECT min(balance) FROM (
                              SELECT sum(amount_minor) OVER (PARTITION BY account_id ORDER BY seq) balance
                              FROM entries JOIN accounts a ON a.id=account_id WHERE NOT system_account) journal),
                           (SELECT count(*) FROM decisions WHERE operation='transfer')""")
                print("entries|outbox|minimum|decisions", evidence)
                assert evidence == "2000|1000|0|10000"
            finally:
                proc.terminate()
                proc.wait(timeout=10)
    finally:
        query("SET client_min_messages=warning; DROP SCHEMA " + schema + " CASCADE")


def run(proc, port, headers):
    def connection():
        return http.client.HTTPConnection("127.0.0.1", port, timeout=20)

    def request(client, route, body=None, key=""):
        client.request("POST" if body else "GET", route, json.dumps(body) if body else None,
                       dict(headers, **{"Idempotency-Key": key}))
        res = client.getresponse()
        data = res.read()
        return res.status, json.loads(data) if data and route != "/metrics" else data

    for _ in range(120):
        if proc.poll() is not None:
            raise RuntimeError("Ledger stopped")
        try:
            client = connection()
            if request(client, "/health/ready")[0] == 200:
                break
        except OSError:
            time.sleep(0.1)
    else:
        raise TimeoutError("readiness")
    ids = []
    for i in range(PAIRS * 2):
        name = f"wallet-{i}"
        balance = 100000 // PAIRS if i % 2 == 0 else 0
        payload = dict(name=name, opening_minor=balance, currency="BRL")
        ids.append(request(client, "/v1/accounts", payload, name)[1]["id"])

    barrier = threading.Barrier(CLIENTS + 1, timeout=30)
    records = []
    samples = []

    def worker(index):
        conn = connection()
        conn.connect()
        barrier.wait()
        for i in range(index, REQUESTS, CLIENTS):
            source = (i % PAIRS) * 2
            payload = dict(from_id=ids[source], to_id=ids[source + 1], amount_minor=100, currency="BRL")
            start = time.monotonic()
            status, result = request(conn, "/v1/transfers", payload, f"tx-{i}")
            ms = (time.monotonic() - start) * 1000
            records.append((i, ms, status, result.get("error")))
        conn.close()

    with concurrent.futures.ThreadPoolExecutor(max_workers=CLIENTS) as pool:
        futures = [pool.submit(worker, i) for i in range(CLIENTS)]
        barrier.wait()
        start = time.monotonic()
        while not all(f.done() for f in futures):
            cpu, ram = subprocess.check_output(
                ["ps", "-o", "%cpu=,rss=", "-p", str(proc.pid)], text=True).split()
            samples.append((float(cpu), int(ram)))
            time.sleep(0.1)
        elapsed = time.monotonic() - start
        for f in futures:
            f.result()

    success = sum(s == 200 for _, _, s, _ in records)
    denied = sum(s == 422 and e == "insufficient_funds" for _, _, s, e in records)
    latencies = sorted(ms for _, ms, _, _ in records)
    report = request(client, "/v1/reconciliation")[1]
    wallets = request(client, "/v1/accounts")[1]
    print(f"{PAIRS=} {success=} {denied=} {elapsed=:.3f} throughput={len(records)/elapsed:.2f}/s")
    print("HTTP p50/p95/p99 ms", [round(latencies[p*100-1], 2) for p in [50, 95, 99]])
    print("CPU % / RSS KiB sampled maxima", [max(values) for values in zip(*samples)])
    print("reconciliation", report)
    print(request(client, "/metrics")[1].decode())
    if "LEDGER_RESULTS" in os.environ:
        Path(os.environ["LEDGER_RESULTS"]).write_text(json.dumps(dict(samples=samples, records=records)))
    assert (success, denied) == (1000, 9000)
    by_id = {w["id"]: w["posted"] for w in wallets}
    assert [by_id[id_] for id_ in ids] == [0, 100000 // PAIRS] * PAIRS
    assert report["ok"] and report["pending_events"] == 1000
    client.close()


if __name__ == "__main__":
    main()

import { useState } from "react";
import {
  mountProduct,
  refresh,
  request,
  time,
  JournalFolio,
  State,
  useData,
  useAction,
  short,
} from "./shell";
import {
  ArrowRight,
  ArrowUpRight,
  Plus,
  RotateCw,
  ChevronRight,
  ArrowLeft,
  CheckCircle2,
  BookOpenText,
} from "lucide-react";
import "@fontsource-variable/hanken-grotesk";
import "./ledger.css";
type Account = {
  id: string;
  name: string;
  currency: string;
  posted: number;
  reserved: number;
  available: number;
};
type Move = {
  id: string;
  from_id: string;
  to_id: string;
  amount_minor: number;
  currency: string;
  created_at: string;
  kind: string;
  event_id: string;
  delivered: boolean;
  status: string;
  reversed: boolean;
};
type Entry = Move & { seq: number; transfer_id: string };
import { money, parseMinor } from "./money";
async function submit(path: string, body?: unknown) {
  const key = crypto.randomUUID();
  try {
    return await request(path, body, "POST", key);
  } catch (error) {
    // Retry a lost HTTP response with the same key, so a commit is never posted twice.
    if (error instanceof TypeError) return request(path, body, "POST", key);
    throw error;
  }
}
function Engraving() {
  return (
    <svg
      viewBox="0 0 400 300"
      aria-hidden="true"
      className="engraving"
      fill="none"
    >
      {Array.from({ length: 56 }, (_, i) => (
        <ellipse
          key={i}
          cx="246"
          cy="134"
          rx="178"
          ry="74"
          transform={`rotate(${i * 3.2} 246 134)`}
        />
      ))}
      {Array.from({ length: 48 }, (_, i) => (
        <ellipse
          key={i}
          cx="246"
          cy="134"
          rx="67"
          ry="39"
          transform={`rotate(${i * 3.75} 246 134)`}
        />
      ))}
    </svg>
  );
}
function Overview({ accounts }: { accounts: Account[] }) {
  const [selected, choose] = useState("BRL");
  const currencies = Array.from(new Set(accounts.map((x) => x.currency)));
  const c = currencies.includes(selected) ? selected : currencies[0];
  const wallets = accounts.filter((x) => x.currency === c);
  const sums = (key: "available" | "posted" | "reserved") =>
    wallets.reduce((n, x) => n + BigInt(x[key]), 0n);
  const format = (n: bigint) =>
    (n / 100n).toLocaleString("en-US") +
    "." +
    (n % 100n).toString().padStart(2, "0");
  const available = format(sums("available"));
  return (
    <div className="total">
      <Engraving />
      <div className="summary">
        <div className="balanceLabel">
          Available balance
          {currencies.length > 1 ? (
            <select
              aria-label="Balance currency"
              value={c}
              onChange={(e) => choose(e.target.value)}
            >
              {currencies.map((currency) => (
                <option key={currency}>{currency}</option>
              ))}
            </select>
          ) : (
            <span>{c}</span>
          )}
        </div>
        <div className={"amount" + (available.length > 13 ? " long" : "")}>
          <span>
            {({ BRL: "R$", EUR: "€", USD: "$" } as Record<string, string>)[c]}
          </span>
          {available}
        </div>
        <dl>
          {(["posted", "reserved"] as const).map((k) => (
            <div key={k}>
              <dt>{k}</dt>
              <dd>
                {c} {format(sums(k))}
              </dd>
            </div>
          ))}
        </dl>
      </div>
    </div>
  );
}
const standalone = import.meta.env.MODE === "standalone";

function Ledger() {
  const a = useData<Account[]>("accounts"),
    t = useData<Move[]>("transfers"),
    h = useData<Move[]>("holds"),
    r = useData<{ ok: boolean; issues: unknown[]; pending_events: number }>(
      "reconciliation",
    );
  const [source, setSource] = useState(""),
    [account, setAccount] = useState(""),
    [before, setBefore] = useState(0);
  const entries = useData<Entry[]>(
    account
      ? "accounts/" + account + "/entries" + (before ? "?before=" + before : "")
      : "",
  );
  const { run, busy, feedback } = useAction();
  const accounts = a.data || [],
    lookup = (id: string) => accounts.find((x) => x.id === id),
    from = lookup(source) || accounts[0];
  const other = accounts.filter(
    (x) => x.currency === from?.currency && x.id !== from?.id,
  );
  const locked = busy || !r.data?.ok || r.isError || a.isError;
  const post = (path: string) => run(() => submit(path), "Journal updated.");
  const [making, make] = useState(false);
  return (
    <>
      <nav>
        <div>
          <a href="/ledger/" className="word">
            <svg
              viewBox="0 0 40 40"
              aria-hidden="true"
              fill="none"
              stroke="currentColor"
              strokeWidth="2.5"
            >
              <path d="M3 13L20 4L37 13L20 22Z M3 20L20 29L37 20 M3 27L20 36L37 27" />
            </svg>
            Ledger
          </a>
          <div className="navlinks">
            <a href="#overview">Overview</a>
            <a href="#wallets">Accounts</a>
            <a href="#activity">Activity</a>
          </div>
          {!standalone && (
            <a className="exit" href="/#projects">
              <ArrowLeft />
              Portfolio
            </a>
          )}
        </div>
      </nav>
      <main id="overview">
        <div className="heading">
          <div>
            <h1>Account overview</h1>
            <div className="subline">
              Double-entry journal <span>·</span> Simulated funds only
            </div>
          </div>
          <div className="row">
            {r.data && <State value={r.data.ok ? "balanced" : "failed"} />}
            <button aria-label="Refresh" onClick={() => refresh()}>
              <RotateCw />
            </button>
          </div>
        </div>
        <div className="desk">
          <div className="wallet-col">
            <Overview accounts={accounts} />
            <div id="wallets">
              <JournalFolio
                title="Wallets"
                right={
                  <button aria-expanded={making} onClick={() => make(!making)}>
                    <Plus />
                    {making ? "Cancel" : "New account"}
                  </button>
                }
              >
                {r.data && !r.data.ok && (
                  <div role="alert">
                    <p>
                      Reconciliation failed. Writes are paused in this console.
                    </p>
                    <pre>{JSON.stringify(r.data.issues, null, 2)}</pre>
                  </div>
                )}
                {making && (
                  <div className="creation">
                    {" "}
                    <form
                      onSubmit={(e) => {
                        e.preventDefault();
                        const f = new FormData(e.currentTarget);
                        run(
                          () =>
                            submit("accounts", {
                              name: f.get("name"),
                              currency: f.get("currency"),
                              opening_minor: parseMinor(
                                String(f.get("amount")),
                                true,
                              ),
                            }),
                          "Account opened.",
                        );
                      }}
                    >
                      <label>
                        Account name
                        <input name="name" required maxLength={50} />
                      </label>
                      <label>
                        Currency
                        <select name="currency">
                          {["BRL", "USD", "EUR"].map((c) => (
                            <option key={c}>{c}</option>
                          ))}
                        </select>
                      </label>
                      <label>
                        Opening balance
                        <input
                          name="amount"
                          maxLength={18}
                          pattern="[0-9]+([.,][0-9]{1,2})?"
                          inputMode="decimal"
                          required
                          defaultValue="0.00"
                        />
                      </label>
                      <button disabled={locked}>
                        <Plus />
                        Create
                      </button>
                    </form>
                  </div>
                )}
                <div className="scroll">
                  <table>
                    <thead>
                      <tr>
                        {["Account", "Reserved", "Available", "Journal"].map(
                          (x) => (
                            <th key={x}>{x}</th>
                          ),
                        )}
                      </tr>
                    </thead>
                    <tbody>
                      {accounts.map((x) => (
                        <tr key={x.id}>
                          <td>
                            <div className="owner">
                              <span aria-hidden="true">
                                {Array.from(x.name)[0].toUpperCase()}
                              </span>
                              <div>
                                {x.name}
                                <small>{short(x.id)}</small>
                              </div>
                            </div>
                          </td>
                          <td>{money(x.reserved, x.currency)}</td>
                          <td>
                            <b>{money(x.available, x.currency)}</b>
                            {x.reserved > 0 && (
                              <small className="individual-posted">
                                Posted · {money(x.posted, x.currency)}
                              </small>
                            )}
                          </td>
                          <td>
                            <button
                              onClick={() => {
                                setAccount(account === x.id ? "" : x.id);
                                setBefore(0);
                              }}
                            >
                              {account === x.id ? "Hide" : "Entries"}
                              <ChevronRight />
                            </button>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </JournalFolio>
            </div>
            {account && (
              <JournalFolio
                title={"Entries / " + lookup(account)?.name}
                right={<button onClick={() => setAccount("")}>Close</button>}
              >
                <div className="scroll">
                  <table>
                    <thead>
                      <tr>
                        <th>Seq</th>
                        <th>Time</th>
                        <th>Reference</th>
                        <th>Type</th>
                        <th>Amount</th>
                      </tr>
                    </thead>
                    <tbody>
                      {entries.data?.map((x) => (
                        <tr key={x.seq}>
                          <td>{x.seq}</td>
                          <td>{time(x.created_at)}</td>
                          <td>{x.transfer_id}</td>
                          <td>{x.kind}</td>
                          <td>{money(x.amount_minor, x.currency)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                {entries.data?.length === 0 && (
                  <p>No journal entries on this page.</p>
                )}
                <div className="tools">
                  <button disabled={!before} onClick={() => setBefore(0)}>
                    Latest
                  </button>
                  <button
                    disabled={entries.data?.length !== 50}
                    onClick={() => setBefore(entries.data!.at(-1)!.seq)}
                  >
                    Older
                  </button>
                </div>
              </JournalFolio>
            )}
          </div>
          <div className="transfer">
            <JournalFolio
              title="Move funds"
              right={
                <span className="arrow">
                  <ArrowUpRight />
                </span>
              }
            >
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const f = new FormData(e.currentTarget);
                  run(
                    () =>
                      submit(String(f.get("action")), {
                        from_id: from.id,
                        to_id: f.get("to"),
                        currency: from.currency,
                        amount_minor: parseMinor(String(f.get("amount"))),
                      }),
                    "Operation recorded.",
                  );
                }}
              >
                <label>
                  From
                  <select
                    value={from?.id || ""}
                    onChange={(e) => setSource(e.target.value)}
                  >
                    {accounts.map((x) => (
                      <option key={x.id} value={x.id}>
                        {x.name} · {x.currency} · {short(x.id)}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  To
                  <select key={from?.id} name="to" required>
                    {other.map((x) => (
                      <option key={x.id} value={x.id}>
                        {x.name} · {short(x.id)}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="amount-input">
                  Amount ({from?.currency})
                  <input
                    name="amount"
                    maxLength={18}
                    required
                    pattern="[0-9]+([.,][0-9]{1,2})?"
                    inputMode="decimal"
                    defaultValue="200.00"
                  />
                </label>
                <label>
                  Action
                  <select name="action">
                    <option value="transfers">Transfer</option>
                    <option value="holds">Hold</option>
                  </select>
                </label>
                <button className="primary" disabled={locked || !other.length}>
                  Submit <ArrowRight />
                </button>
              </form>
              {!other.length && a.data && (
                <p>Create a second account in this currency first.</p>
              )}
              {feedback}
              <div className="checked">
                <CheckCircle2 />{" "}
                {!r.data
                  ? "Checking outbox…"
                  : standalone
                    ? `Local outbox · ${r.data.pending_events} stored`
                    : r.data.pending_events === 0
                      ? "All events sent to Relay"
                      : r.data.pending_events + " waiting for Relay"}
              </div>
            </JournalFolio>
          </div>
        </div>
        <div id="activity">
          <h2 className="title">Recent activity</h2>
          {[a, t, h, r, entries].some((q) => q.isError) && (
            <p role="alert">Unable to refresh journal data.</p>
          )}
          {[
            { title: "Holds", data: h.data, hold: true },
            { title: "Transfers", data: t.data, hold: false },
          ].map(({ title, data, hold }) => (
            <JournalFolio
              key={title}
              title={title}
              right={
                <small>
                  {data?.length ?? 0} records
                  {!hold && data?.length === 100 ? " · most recent" : ""}
                </small>
              }
            >
              {data?.length ? (
                <div className="scroll">
                  <table>
                    <thead>
                      <tr>
                        <th>Time</th>
                        <th>Route</th>
                        <th>Amount</th>
                        <th>{hold ? "State" : "Outbox"}</th>
                        <th>{hold ? "Actions" : "Operation"}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.map((x) => (
                        <tr key={x.id}>
                          <td>{time(x.created_at)}</td>
                          <td>
                            {lookup(x.from_id)?.name} → {lookup(x.to_id)?.name}
                          </td>
                          <td>{money(x.amount_minor, x.currency)}</td>
                          <td>
                            {hold ? (
                              <State value={x.status} />
                            ) : (
                              <div>
                                <State
                                  value={
                                    x.delivered
                                      ? "delivered"
                                      : standalone
                                        ? "stored"
                                        : "pending"
                                  }
                                />
                                <small
                                  title={
                                    standalone
                                      ? "Local outbox event ID"
                                      : "Accepted by Relay, independent of final webhook delivery"
                                  }
                                >
                                  {x.event_id}
                                </small>
                              </div>
                            )}
                          </td>
                          <td>
                            <div className="row">
                              {hold ? (
                                x.status === "active" &&
                                ["capture", "release"].map((cmd) => (
                                  <button
                                    key={cmd}
                                    disabled={locked}
                                    onClick={() =>
                                      post("holds/" + x.id + "/" + cmd)
                                    }
                                  >
                                    {cmd}
                                  </button>
                                ))
                              ) : (
                                <>
                                  {x.kind}
                                  {x.reversed
                                    ? " · reversed"
                                    : x.kind !== "reversal" && (
                                        <button
                                          disabled={locked}
                                          onClick={() => {
                                            if (
                                              confirm(
                                                "Create a compensating transaction?",
                                              )
                                            )
                                              post(
                                                "transfers/" +
                                                  x.id +
                                                  "/reversals",
                                              );
                                          }}
                                        >
                                          Reverse
                                        </button>
                                      )}
                                </>
                              )}
                            </div>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              ) : (
                <p>
                  {data
                    ? "No " + title.toLowerCase() + " recorded."
                    : "Loading…"}
                </p>
              )}
            </JournalFolio>
          ))}
        </div>
        <footer>
          <span>Ledger · Local sandbox</span>
          <div className="row">
            <a href="/ledger/docs" target="_blank" rel="noreferrer">
              <BookOpenText />
              API docs
            </a>
            <a href="/ledger/metrics" target="_blank" rel="noreferrer">
              Metrics
              <ArrowUpRight />
            </a>
          </div>
        </footer>
      </main>
    </>
  );
}
mountProduct(<Ledger />);

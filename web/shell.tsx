import { useEffect, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import {
  QueryClient,
  QueryClientProvider,
  useQuery,
} from "@tanstack/react-query";
import { BadgeCheck, ArrowRight } from "lucide-react";
import "@fontsource/ibm-plex-mono/latin-400.css";
import "@fontsource/ibm-plex-mono/latin-600.css";

export const app = document.body.dataset.app!;
const cache = new QueryClient({
  defaultOptions: {
    queries: {
      retry: false,
      refetchInterval: 4000,
      refetchOnWindowFocus: true,
    },
  },
});
export const refresh = () => cache.invalidateQueries();
export function useData<T>(path: string) {
  return useQuery<T>({
    queryKey: [path],
    queryFn: () => request(path),
    enabled: !!path,
  });
}
export async function request(
  path: string,
  body?: unknown,
  method = "GET",
  key = crypto.randomUUID(),
) {
  const r = await fetch("/" + app + "/v1/" + path, {
    method,
    headers: { "Content-Type": "application/json", "Idempotency-Key": key },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await r.text();
  let result;
  try {
    result = JSON.parse(text);
  } catch {
    result = text;
  }
  if (!r.ok)
    throw Error(
      result?.error ||
        result?.message ||
        text ||
        "Request failed (" + r.status + ")",
    );
  return result;
}
export function useAction() {
  const [busy, setBusy] = useState(false),
    [error, setError] = useState(""),
    [notice, setNotice] = useState("");
  async function run(fn: () => Promise<unknown>, message = "") {
    if (busy) return;
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await fn();
      setNotice(message);
      await refresh();
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  }
  return {
    run,
    busy,
    feedback: (
      <>
        {error && <p role="alert">{error}</p>}
        {notice && (
          <p role="status">
            <BadgeCheck aria-hidden="true" />
            {notice}
          </p>
        )}
      </>
    ),
  };
}
export function time(s: string | null) {
  return s
    ? new Date(s).toLocaleString("en-GB", {
        month: "short",
        day: "numeric",
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
      })
    : "—";
}
export const short = (s: string) => s.slice(0, 8);
export function State({ value }: { value: string }) {
  return (
    <span className={"state " + value}>
      {value === "balanced" || value === "stored" ? (
        <BadgeCheck aria-hidden="true" />
      ) : (
        <i />
      )}
      {value.replaceAll("_", " ")}
    </span>
  );
}
export function JournalFolio({
  title,
  right,
  children,
}: {
  title: string;
  right?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="journal-folio" aria-label={title}>
      <header>
        <h2>{title}</h2>
        {right}
      </header>
      {children}
    </section>
  );
}
function VaultSeal() {
  return (
    <svg
      viewBox="0 0 96 96"
      className="vault-seal"
      fill="none"
      stroke="currentColor"
      aria-hidden="true"
    >
      {Array.from({ length: 32 }, (_, i) => (
        <ellipse
          key={i}
          cx="48"
          cy="48"
          rx="45"
          ry="30"
          strokeWidth=".55"
          transform={`rotate(${i * 5.625} 48 48)`}
        />
      ))}
      <circle cx="48" cy="48" r="26" strokeWidth="1.5" />
      <path
        d="M32 42l16-9 16 9-16 9z M32 49l16 9 16-9 M32 56l16 9 16-9"
        strokeWidth="2.4"
      />
    </svg>
  );
}
function Session({ children }: { children: ReactNode }) {
  const login = async (token: string) => {
    const r = await fetch("/session", {
      method: "POST",
      headers: { "X-Local-Session": token },
    });
    if (!r.ok) throw Error("Invalid session key");
    await refresh();
  };
  const [token, setToken] = useState(""),
    act = useAction();
  const auth = useQuery({
    queryKey: ["session"],
    queryFn: async () => {
      const r = await fetch("/" + app + "/health/ready");
      return r.status;
    },
    refetchInterval: 10000,
  });
  useEffect(() => {
    if (location.hash.startsWith("#key=")) {
      const t = location.hash.slice(5);
      history.replaceState(null, "", location.pathname);
      act.run(() => login(t));
    }
  }, []);
  if (auth.data === 401)
    return (
      <main className="vault">
        <section className="vault-card" aria-labelledby="vault-title">
          <VaultSeal />
          <h1 id="vault-title">Ledger</h1>
          <p>Enter your local session key to open the journal.</p>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              act.run(() => login(token));
            }}
          >
            <label>
              Session key
              <input
                type="password"
                autoComplete="off"
                required
                value={token}
                onChange={(e) => setToken(e.target.value.trim())}
              />
            </label>
            <button className="primary" disabled={act.busy}>
              Unlock <ArrowRight aria-hidden="true" />
            </button>
          </form>
          {act.feedback}
        </section>
      </main>
    );
  if (auth.data !== 200)
    return (
      <p role="status">
        {auth.isPending ? "Connecting…" : "Service unavailable. Retrying…"}
      </p>
    );
  return <>{children}</>;
}
export function mountProduct(view: ReactNode, isPublic = false) {
  createRoot(document.getElementById("root")!).render(
    <QueryClientProvider client={cache}>
      {isPublic ? view : <Session>{view}</Session>}
    </QueryClientProvider>,
  );
}

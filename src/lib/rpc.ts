/** The one seam between the panel and whatever is carrying its calls.
 *
 *  Under Tauri that is the webview IPC: `invoke` for commands, `listen` for
 *  pushed events. Served over HTTP to a browser — a phone, say — it is a single
 *  WebSocket carrying both directions. Nothing above this file knows which.
 *
 *  Every caller uses `call()` and `subscribe()`; no component imports
 *  `@tauri-apps/api` directly any more.
 *
 *  The WebSocket half is written and not yet reachable: nothing serves it, and
 *  `isRemote` and `setKey` are exported for the key prompt that would. Its
 *  counterpart on the Rust side is `api::dispatch`, which carries the same
 *  note. */

export type Args = Record<string, unknown>;

/** Tauri injects this before any of our code runs, so the check is sound at
 *  module scope. A browser tab served by the remote server has no such object. */
const TAURI = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export function isRemote(): boolean {
  return !TAURI;
}

/* ------------------------------------------------------------------ Tauri -- */

type Invoke = <T>(cmd: string, args?: Args) => Promise<T>;
type Listen = <T>(
  event: string,
  handler: (e: { payload: T }) => void
) => Promise<() => void>;

/** Imported lazily: the module does not exist in a plain browser build path,
 *  and a static import would be evaluated there too. */
let tauriApi: Promise<{ invoke: Invoke; listen: Listen }> | null = null;

function api() {
  tauriApi ??= (async () => {
    const [core, event] = await Promise.all([
      import("@tauri-apps/api/core"),
      import("@tauri-apps/api/event"),
    ]);
    return {
      invoke: core.invoke as Invoke,
      listen: event.listen as Listen,
    };
  })();
  return tauriApi;
}

/* ----------------------------------------------------------------- remote -- */

/** The access key is held in `sessionStorage`, not a cookie: a cookie is
 *  attached to requests the user did not make, and this one must not be. It
 *  dies with the tab. */
const KEY_SLOT = "fleetview.key";

export function storedKey(): string | null {
  try {
    return sessionStorage.getItem(KEY_SLOT);
  } catch {
    return null;
  }
}

export function setKey(key: string): void {
  try {
    sessionStorage.setItem(KEY_SLOT, key);
  } catch {
    /* private mode: the key then lives only in memory below */
  }
  memKey = key;
  // A new key means the old socket is authenticated as somebody else.
  reset();
}

let memKey: string | null = null;

function key(): string | null {
  return memKey ?? storedKey();
}

/** The page is served from `/<prefix>/`, and the socket sits beside it. Derived
 *  from the document URL so the prefix never has to be configured twice. */
function socketUrl(): string {
  const base = location.pathname.replace(/\/[^/]*$/, "/");
  const scheme = location.protocol === "https:" ? "wss:" : "ws:";
  return `${scheme}//${location.host}${base}ws`;
}

interface Pending {
  resolve: (v: unknown) => void;
  reject: (e: Error) => void;
}

type Handler = (payload: unknown) => void;

let socket: WebSocket | null = null;
let opening: Promise<WebSocket> | null = null;
let seq = 0;
const pending = new Map<number, Pending>();
const handlers = new Map<string, Set<Handler>>();
let backoff = 500;

/** Listeners survive a dropped connection; in-flight calls do not — the caller
 *  gets an error and decides whether that matters. */
function reset(): void {
  const dead = socket;
  socket = null;
  opening = null;
  dead?.close();
  for (const p of pending.values()) p.reject(new Error("rpc: disconnected"));
  pending.clear();
}

function connect(): Promise<WebSocket> {
  if (socket?.readyState === WebSocket.OPEN) return Promise.resolve(socket);
  opening ??= new Promise<WebSocket>((resolve, reject) => {
    const k = key();
    // The key travels as a subprotocol. A query string would be written to
    // every proxy and access log between here and the panel.
    const ws = k
      ? new WebSocket(socketUrl(), [`fleetview.key.${k}`])
      : new WebSocket(socketUrl());

    ws.onopen = () => {
      socket = ws;
      backoff = 500;
      resolve(ws);
    };

    ws.onmessage = (e) => {
      let msg: {
        id?: number;
        ok?: boolean;
        data?: unknown;
        error?: string;
        event?: string;
        payload?: unknown;
      };
      try {
        msg = JSON.parse(e.data as string);
      } catch {
        return;
      }
      if (typeof msg.id === "number") {
        const p = pending.get(msg.id);
        if (!p) return;
        pending.delete(msg.id);
        if (msg.ok) p.resolve(msg.data);
        else p.reject(new Error(msg.error ?? "rpc: call failed"));
        return;
      }
      if (msg.event) {
        for (const fn of handlers.get(msg.event) ?? []) fn(msg.payload);
      }
    };

    ws.onerror = () => {
      if (socket !== ws) reject(new Error("rpc: cannot reach the panel"));
    };

    ws.onclose = () => {
      const wasOpen = socket === ws;
      reset();
      if (!wasOpen) {
        reject(new Error("rpc: connection refused"));
        return;
      }
      // Reconnect only while something is still listening: an idle tab should
      // not keep knocking.
      if (handlers.size === 0) return;
      const wait = backoff;
      backoff = Math.min(backoff * 2, 15_000);
      setTimeout(() => void connect().catch(() => {}), wait);
    };
  }).catch((e) => {
    opening = null;
    throw e;
  });
  return opening;
}

/* ------------------------------------------------------------------- api --- */

/** Told about every call that finishes: the command, how long it took, and the
 *  error if it failed. `src/lib/log.ts` installs one when the diagnostic log is
 *  switched on; nothing else listens.
 *
 *  Injected rather than imported so this file keeps knowing nothing about the
 *  rest of the panel — and so the logger, which makes a call of its own, cannot
 *  be reached by the call it makes. */
export type CallWatcher = (cmd: string, ms: number, error?: string) => void;

let watcher: CallWatcher | null = null;

export function watchCalls(fn: CallWatcher | null): void {
  watcher = fn;
}

/** Runs a command. The name and arguments are exactly what the Tauri command
 *  takes, so the remote server can dispatch on the same pair. */
export async function call<T>(cmd: string, args?: Args): Promise<T> {
  // `log_write` is the logger's own call: timing it would log the logging.
  if (!watcher || cmd === "log_write") return invoke<T>(cmd, args);
  const began = performance.now();
  try {
    const result = await invoke<T>(cmd, args);
    watcher?.(cmd, performance.now() - began);
    return result;
  } catch (e) {
    watcher?.(cmd, performance.now() - began, String(e));
    throw e;
  }
}

async function invoke<T>(cmd: string, args?: Args): Promise<T> {
  if (TAURI) return (await api()).invoke<T>(cmd, args);
  const ws = await connect();
  const id = ++seq;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, {
      resolve: resolve as (v: unknown) => void,
      reject,
    });
    ws.send(JSON.stringify({ id, cmd, args: args ?? {} }));
  });
}

/** Subscribes to a pushed event. The returned function unsubscribes; it is
 *  safe to call twice. */
export async function subscribe<T>(
  event: string,
  fn: (payload: T) => void
): Promise<() => void> {
  if (TAURI) {
    const off = await (await api()).listen<T>(event, (e) => fn(e.payload));
    return off;
  }
  const set = handlers.get(event) ?? new Set<Handler>();
  const wrapped: Handler = (p) => fn(p as T);
  set.add(wrapped);
  handlers.set(event, set);
  // A failure to connect is reported through the first `call`, not here: a
  // subscription that cannot be established yet is retried by the socket.
  void connect().catch(() => {});
  return () => {
    const live = handlers.get(event);
    if (!live) return;
    live.delete(wrapped);
    if (live.size === 0) handlers.delete(event);
  };
}

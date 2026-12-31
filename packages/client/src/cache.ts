import type { Session } from "./protocol.ts";
import type { Snapshot } from "./session-state.ts";

export type CachedRows = Snapshot & { sessionId: string; savedAt: number };

/** What the app needs from local storage. Every method treats a failure as "nothing cached". */
export interface Cache {
  sessions(): Promise<Session[] | undefined>;
  saveSessions(sessions: Session[]): Promise<void>;
  rows(sessionId: string): Promise<CachedRows | undefined>;
  saveRows(rows: CachedRows): Promise<void>;
  removeRows(sessionId: string): Promise<void>;
}

const MAX_CACHED_SESSIONS = 30;
/** Raise this when the saved shape changes. Everything saved in an older shape is then thrown away. */
const VERSION = 2;

function done<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export class IndexedDbCache implements Cache {
  #db: Promise<IDBDatabase>;

  constructor(name = "ade-cache", factory: IDBFactory = indexedDB) {
    const request = factory.open(name, VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      for (const store of [...db.objectStoreNames]) db.deleteObjectStore(store);
      db.createObjectStore("meta");
      db.createObjectStore("rows", { keyPath: "sessionId" }).createIndex("savedAt", "savedAt");
    };
    this.#db = done(request);
    this.#db.catch(() => {});
  }

  async #run<T>(store: "meta" | "rows", mode: IDBTransactionMode, work: (s: IDBObjectStore) => IDBRequest<T>) {
    try {
      const db = await this.#db;
      // "relaxed" skips a disk flush. Losing the newest save in a power cut only costs a fetch.
      const tx = db.transaction(store, mode, { durability: "relaxed" });
      return await done(work(tx.objectStore(store)));
    } catch (error) {
      console.warn("cache", error);
      return undefined;
    }
  }

  async sessions() {
    return (await this.#run("meta", "readonly", (s) => s.get("sessions"))) as Session[] | undefined;
  }

  async saveSessions(sessions: Session[]) {
    await this.#run("meta", "readwrite", (s) => s.put(sessions, "sessions"));
  }

  async rows(sessionId: string) {
    return (await this.#run("rows", "readonly", (s) => s.get(sessionId))) as CachedRows | undefined;
  }

  async saveRows(rows: CachedRows) {
    await this.#run("rows", "readwrite", (s) => s.put(rows));
    const count = (await this.#run("rows", "readonly", (s) => s.count())) ?? 0;
    if (count <= MAX_CACHED_SESSIONS) return;
    const oldest = await this.#run("rows", "readonly", (s) => s.index("savedAt").getAllKeys(null, count - MAX_CACHED_SESSIONS));
    for (const key of oldest ?? []) await this.#run("rows", "readwrite", (s) => s.delete(key));
  }

  async removeRows(sessionId: string) {
    await this.#run("rows", "readwrite", (s) => s.delete(sessionId));
  }
}

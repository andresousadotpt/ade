import type { Session, Turn } from "./protocol.ts";
import type { Snapshot } from "./session-state.ts";

export type CachedRows = Snapshot & { sessionId: string; savedAt: number; turns?: Turn[] };

/** What the app needs from local storage. Every method treats a failure as "nothing cached". */
export interface Cache {
  sessions(): Promise<Session[] | undefined>;
  saveSessions(sessions: Session[]): Promise<void>;
  rows(sessionId: string): Promise<CachedRows | undefined>;
  saveRows(rows: CachedRows): Promise<void>;
  removeRows(sessionId: string): Promise<void>;
  /** Deletes everything. */
  clear(): Promise<void>;
  /** Deletes everything, and the place for it. Nothing uses it after that. */
  remove?(): Promise<void>;
}

const MAX_CACHED_SESSIONS = 30;
/** Raise this when the saved shape changes. Everything saved in an older shape is then thrown away. */
const VERSION = 5;

function done<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

export class IndexedDbCache implements Cache {
  #name: string;
  #factory: IDBFactory;
  #db: Promise<IDBDatabase> | undefined;

  constructor(name = "ade-cache", factory: IDBFactory = indexedDB) {
    this.#name = name;
    this.#factory = factory;
    void this.#open().catch(() => {});
  }

  #open(): Promise<IDBDatabase> {
    if (this.#db) return this.#db;
    const request = this.#factory.open(this.#name, VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      for (const store of [...db.objectStoreNames]) db.deleteObjectStore(store);
      db.createObjectStore("meta");
      db.createObjectStore("rows", { keyPath: "sessionId" }).createIndex("savedAt", "savedAt");
    };
    const opened = done(request);
    const gone = () => { if (this.#db === opened) this.#db = undefined; };
    // A phone can close it while the page sleeps. The next use then opens it again.
    opened.then((db) => {
      db.onclose = gone;
      // Another window deletes it.
      db.onversionchange = () => {
        db.close();
        gone();
      };
    }, () => {});
    return (this.#db = opened);
  }

  async #run<T>(store: "meta" | "rows", mode: IDBTransactionMode, work: (s: IDBObjectStore) => IDBRequest<T>) {
    try {
      // "relaxed" skips a disk flush. Losing the newest save in a power cut only costs a fetch.
      const start = async () => (await this.#open()).transaction(store, mode, { durability: "relaxed" });
      // Safari does not always say that it closed the database. Then this is the first sign.
      const tx = await start().catch(() => { this.#db = undefined; return start(); });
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

  async clear() {
    await Promise.all([this.#run("rows", "readwrite", (s) => s.clear()), this.#run("meta", "readwrite", (s) => s.clear())]);
  }

  async remove() {
    // First what is in it. Another window could keep the database open.
    await this.clear();
    try {
      (await this.#open()).close();
      await done(this.#factory.deleteDatabase(this.#name));
    } catch (error) {
      console.warn("cache", error);
    }
  }
}

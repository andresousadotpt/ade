// A setting that this computer remembers by itself. The page that shows it follows when another computer changes it.

export type KeptSetting<T> = {
  /** The same object until it changes. */
  get: () => T;
  set: (value: T) => void;
  subscribe: (listener: () => void) => () => void;
};

/** `read` gets null when nothing is saved, and must take whatever is there. */
export function keptSetting<T>(key: string, read: (saved: string | null) => T, print: (value: T) => string): KeptSetting<T> {
  const listeners = new Set<() => void>();
  let last: { saved: string | null; value: T } | undefined;
  return {
    get: () => {
      const saved = localStorage.getItem(key);
      if (last?.saved !== saved || !last) last = { saved, value: read(saved) };
      return last.value;
    },
    set: (value) => {
      localStorage.setItem(key, print(value));
      for (const listener of listeners) listener();
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
  };
}

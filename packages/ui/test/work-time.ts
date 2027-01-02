type Usage = { user: number; system: number };
const { process } = globalThis as unknown as { process: { threadCpuUsage: (before?: Usage) => Usage } };

/** How many milliseconds the processor worked on it. On a busy computer, the clock counts the work of others, too. */
export function workTime(work: () => void): number {
  const before = process.threadCpuUsage();
  work();
  const { user, system } = process.threadCpuUsage(before);
  return (user + system) / 1_000;
}

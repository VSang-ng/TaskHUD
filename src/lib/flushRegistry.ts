export type FlushHandler = () => Promise<void>;

const handlers = new Set<FlushHandler>();

/**
 * Registers an async flush handler for pending debounced edits.
 * Returns an unregister function to call on unmount.
 */
export function registerFlushHandler(fn: FlushHandler): () => void {
  handlers.add(fn);
  return () => {
    handlers.delete(fn);
  };
}

/**
 * Invokes all currently registered flush handlers concurrently and waits for
 * all of them to settle. Individual handler failures are isolated.
 */
export async function flushAllPendingSaves(): Promise<void> {
  if (handlers.size === 0) {
    return;
  }
  const snapshot = Array.from(handlers);
  await Promise.allSettled(
    snapshot.map((handler) => {
      try {
        return Promise.resolve(handler());
      } catch (err: unknown) {
        return Promise.reject(err);
      }
    }),
  );
}

/**
 * Flushes all registered pending saves bounded by a timeout so app quit
 * never hangs indefinitely on a stalled IPC call.
 */
export async function flushAllPendingSavesWithTimeout(
  timeoutMs: number,
): Promise<void> {
  let timerId: ReturnType<typeof setTimeout> | null = null;
  const timeoutPromise = new Promise<void>((resolve) => {
    timerId = setTimeout(() => {
      timerId = null;
      resolve();
    }, timeoutMs);
  });

  try {
    await Promise.race([flushAllPendingSaves(), timeoutPromise]);
  } finally {
    if (timerId !== null) {
      clearTimeout(timerId);
    }
  }
}

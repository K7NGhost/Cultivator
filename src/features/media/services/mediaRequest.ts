/** Settle cancelled/stalled WebView and IPC work without waiting for its producer. */
export function withMediaDeadline<T>(work: Promise<T>, timeoutMs: number, message: string, signal?: AbortSignal): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    let settled = false;
    const cleanup = () => { clearTimeout(timer); signal?.removeEventListener("abort", abort); };
    const finish = (callback: () => void) => {
      if (settled) return;
      settled = true;
      cleanup();
      callback();
    };
    const abort = () => finish(() => reject(signal?.reason ?? new DOMException("Media request cancelled", "AbortError")));
    const timer = setTimeout(() => finish(() => reject(new Error(message))), timeoutMs);
    signal?.addEventListener("abort", abort, { once: true });
    work.then(value => finish(() => resolve(value)), error => finish(() => reject(error)));
    if (signal?.aborted) abort();
  });
}

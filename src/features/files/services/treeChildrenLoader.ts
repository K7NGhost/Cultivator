type Job<T> = {
  key: string;
  work: () => Promise<T>;
  promise: Promise<T>;
  resolve: (value: T) => void;
  reject: (error: unknown) => void;
  timer?: ReturnType<typeof setTimeout>;
};

/** Bound restored branches and release slots even when an IPC call never settles. */
export class TreeChildrenLoader<T> {
  private pending = new Map<string, Job<T>>();
  private queued: Job<T>[] = [];
  private running = 0;
  private generation = 0;
  constructor(private concurrency = 4, private timeoutMs = 30_000) {}

  has(key: string) { return this.pending.has(key); }

  load(key: string, work: () => Promise<T>): Promise<T> {
    const existing = this.pending.get(key);
    if (existing) return existing.promise;
    let resolve!: Job<T>["resolve"], reject!: Job<T>["reject"];
    const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
    const job = { key, work, promise, resolve, reject };
    this.pending.set(key, job);
    this.queued.push(job);
    this.drain();
    return promise;
  }

  clear() {
    this.generation++;
    for (const job of this.pending.values()) {
      clearTimeout(job.timer);
      job.reject(new DOMException("Folder loading cancelled", "AbortError"));
    }
    this.pending.clear();
    this.queued = [];
    this.running = 0;
  }

  private drain() {
    while (this.running < this.concurrency && this.queued.length) {
      const job = this.queued.shift()!;
      const generation = this.generation;
      this.running++;
      const finish = (error: unknown, value?: T) => {
        if (generation !== this.generation || this.pending.get(job.key) !== job) return;
        clearTimeout(job.timer);
        this.pending.delete(job.key);
        this.running--;
        if (error) job.reject(error); else job.resolve(value!);
        this.drain();
      };
      job.timer = setTimeout(() => finish(new Error("Folder loading timed out. Retry to load its children.")), this.timeoutMs);
      Promise.resolve().then(() => generation === this.generation ? job.work() : undefined)
        .then(value => finish(null, value), error => finish(error || new Error("Folder loading failed.")));
    }
  }
}

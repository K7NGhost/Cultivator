import { expect, test } from "bun:test";
import { withMediaDeadline } from "../src/features/media/services/mediaRequest";
import { VirtualMediaCache } from "../src/features/media/services/virtualMediaCache";
import { CachedThumbnailBatcher } from "../src/features/media/services/cachedThumbnailBatcher";
import { galleryScrollAnchor } from "../src/features/media/services/galleryScrollAnchor";
import type { FileViewMediaPage } from "../src/features/media/services/mediaRepository";
import type { MediaItem } from "../src/features/media/model/types";

function page(offset: number): FileViewMediaPage {
  return { offset, limit: 2, totalCount: 100, hasNextPage: offset < 98,
    items: [offset, offset + 1].map(index => ({ id: String(index), path: `image-${index}` }) as MediaItem) };
}
async function until(check: () => boolean) {
  for (let i = 0; i < 100 && !check(); i++) await Bun.sleep(2);
  expect(check()).toBe(true);
}

test("fast jumps recover after obsolete page requests stall", async () => {
  const calls: number[] = [];
  let latePage!: (value: FileViewMediaPage) => void;
  const cache = new VirtualMediaCache(page(0), offset => {
    calls.push(offset);
    if (offset === 10) return new Promise(resolve => { latePage = resolve; });
    if (offset === 12) return new Promise(() => {});
    return Promise.resolve(page(offset));
  }, () => {}, 8, 10);
  cache.setRange(10, 11);
  await until(() => calls.length === 2);
  cache.setRange(80, 81);
  await until(() => cache.itemAt(80)?.id === "80");
  expect(cache.hasError).toBe(false);
  latePage(page(10));
  await Bun.sleep(1);
  expect(cache.itemAt(10)).toBeUndefined();
  expect(cache.itemAt(80)?.id).toBe("80");
  cache.dispose();
});

test("a timed out visible page can be retried and disposed pages cannot update the grid", async () => {
  let stalled = true;
  let changes = 0;
  const cache = new VirtualMediaCache(page(0), offset => stalled ? new Promise(() => {}) : Promise.resolve(page(offset)),
    () => { changes++; }, 8, 10);
  cache.setRange(50, 51);
  await until(() => cache.hasError);
  // Let the two in-flight requests settle before retrying failed pages.
  await Bun.sleep(25);
  stalled = false;
  cache.retry();
  await until(() => !!cache.itemAt(50));
  expect(cache.hasError).toBe(false);
  cache.dispose();
  const before = changes;
  cache.setRange(90, 91);
  await Bun.sleep(15);
  expect(changes).toBe(before);
});

test("cancelled stalled thumbnail lookups do not block the next scroll range forever", async () => {
  const calls: string[] = [];
  const batcher = new CachedThumbnailBatcher(async (_casePath, requests) => {
    const request = requests[0];
    calls.push(request.sourcePath);
    if (request.sourcePath.startsWith("stalled")) return new Promise(() => {});
    return [{ id: request.id, path: "thumbnail.jpg" }];
  }, 1, 2, 10);
  const first = new AbortController(), second = new AbortController();
  const old = [batcher.read("case", "stalled-1", first.signal), batcher.read("case", "stalled-2", second.signal)];
  await until(() => calls.length === 2);
  first.abort(); second.abort();
  expect(await Promise.all(old)).toEqual([null, null]);
  expect(await batcher.read("case", "new-viewport", new AbortController().signal)).toBe("thumbnail.jpg");
});

test("deadlines ignore late producer results and cancellation settles immediately", async () => {
  let finish!: (value: string) => void;
  const work = withMediaDeadline(new Promise<string>(resolve => { finish = resolve; }), 5, "stalled");
  await expect(work).rejects.toThrow("stalled");
  finish("too late");
  await expect(work).rejects.toThrow("stalled");
  const controller = new AbortController();
  const cancelled = withMediaDeadline(new Promise(() => {}), 1000, "timeout", controller.signal);
  const rejected = cancelled.catch(error => error);
  controller.abort();
  expect((await rejected).name).toBe("AbortError");
});

test("refresh preserves partial rows and clamps only when the collection shrinks", () => {
  const layout = { columns: 5, rowHeight: 150 };
  expect(galleryScrollAnchor(1234.5, layout, layout, 10000, 600)).toBeCloseTo(1234.5);
  expect(galleryScrollAnchor(1234.5, layout, { columns: 4, rowHeight: 200 }, 10000, 600)).toBeCloseTo(2046);
  expect(galleryScrollAnchor(1234.5, layout, layout, 10, 150)).toBe(150);
});

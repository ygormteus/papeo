import assert from "node:assert/strict";
import { mediaBlob, observeMedia, photoPreview, previewSize, stringBytes, trimCache } from "../src/lib/mediaCache.ts";

const cache = new Map([["old", "1234"], ["playing", "1234"], ["new", "1234"]]);
trimCache(cache, 2, 16, stringBytes, new Set(["playing"]));
assert.deepEqual([...cache.keys()], ["playing", "new"]);
cache.set("old", "1234"); // an evicted item can be loaded again
trimCache(cache, 2, 16, stringBytes, new Set(["playing", "old"]));
assert.deepEqual([...cache.keys()], ["playing", "old"]);
trimCache(cache, 1, 1, stringBytes, new Set(["playing"]));
assert.deepEqual([...cache.keys()], ["playing"]); // active playback may exceed the budget
trimCache(cache, 1, 1, stringBytes);
assert.equal(cache.size, 0); // once playback stops it can be evicted
const large = new Map([["large", "x".repeat(100)]]);
trimCache(large, 40, 20, stringBytes);
assert.equal(large.size, 0);
assert.equal(stringBytes("abcd"), 8);
const withMime = (mime) => Uint8Array.of(1, 0, 255, ...new TextEncoder().encode(mime), mime.length).buffer;
for (const mime of ["audio/ogg", "video/mp4", "image/jpeg", "image/webp"]) {
  const blob = mediaBlob(withMime(mime));
  assert.equal(blob.type, mime);
  assert.deepEqual(Array.from(new Uint8Array(await blob.arrayBuffer())), [1, 0, 255]);
}
for (const bad of [withMime("text/html"), withMime("image/svg+xml"), Uint8Array.of(80).buffer, new ArrayBuffer(0)]) {
  assert.throws(() => mediaBlob(bad));
}
let intersection;
let disconnected = false;
globalThis.IntersectionObserver = class {
  constructor(cb) { intersection = cb; }
  observe() {}
  disconnect() { disconnected = true; }
};
const requests = [];
const images = [];
const action = observeMedia({}, () => new Promise((resolve) => requests.push(resolve)), (data) => images.push(data));
const scroll = (isIntersecting) => intersection([{ isIntersecting }]);
scroll(true);
scroll(false);
scroll(true);
requests[1]("nova");
requests[0]("antiga");
await Promise.resolve();
assert.deepEqual(images, [null, "nova"]);
scroll(false);
scroll(true);
action.destroy();
requests[2]("tarde");
await Promise.resolve();
assert.equal(disconnected, true);
assert.deepEqual(images, [null, "nova", null, null]);
assert.deepEqual(previewSize(2400, 1600, 3), { resizeWidth: 720, resizeHeight: 480 });
assert.deepEqual(previewSize(600, 1200, 1), { resizeWidth: 180, resizeHeight: 360 });
assert.equal(previewSize(30, 80, 2), undefined);
assert.equal(previewSize(0, 300, 1), undefined);
const page = new EventTarget();
page.hidden = false;
const revoked = [];
const originalRevoke = URL.revokeObjectURL;
URL.revokeObjectURL = (url) => revoked.push(url);
const pending = [];
const seen = [];
const visible = observeMedia({ownerDocument: page}, () => new Promise((resolve) => pending.push(resolve)), (value) => seen.push(value));
scroll(true);
page.hidden = true;
page.dispatchEvent(new Event("visibilitychange"));
pending.shift()("blob:late");
await Promise.resolve();
assert.deepEqual(revoked, ["blob:late"]);
page.hidden = false;
page.dispatchEvent(new Event("visibilitychange"));
pending.shift()("blob:now");
await Promise.resolve();
visible.destroy();
assert.deepEqual(revoked, ["blob:late", "blob:now"]);
assert.deepEqual(seen, [null, "blob:now", null]);
URL.revokeObjectURL = originalRevoke;
const jpeg = "data:image/jpeg;base64,AA==";
let closed = 0;
globalThis.createImageBitmap = async (_, size) => ({
  width: size.resizeWidth, height: size.resizeHeight, close: () => closed++,
});
globalThis.document = {
  createElement: () => ({ getContext: () => ({ drawImage() {} }), toBlob: (cb) => cb(new Blob(["test"])) }),
};
const thumb = await photoPreview(jpeg, 2000, 1000);
assert.ok(thumb.startsWith("blob:"));
URL.revokeObjectURL(thumb);
assert.equal(closed, 1);
assert.equal(await photoPreview("data:image/gif;base64,AA==", 900, 900), "data:image/gif;base64,AA==");
globalThis.createImageBitmap = async () => { throw Error("unsupported"); };
assert.equal(await photoPreview(jpeg, 1000, 800), jpeg);
const { deferBubble } = await import("../src/lib/deferBubble.ts");
let observeSize;
let flush;
let scheduled = 0;
globalThis.CSS = { supports() { return true; } };
globalThis.HTMLElement = class {
  isConnected = true;
  style = {};
};
globalThis.ResizeObserver = class {
  constructor(callback) { observeSize = (entries) => callback(entries, this); }
  observe() {}
  unobserve() {}
};
globalThis.requestAnimationFrame = (fn) => { flush = fn; return ++scheduled; };
globalThis.cancelAnimationFrame = () => { flush = null; };
const bubbles = [new HTMLElement(), new HTMLElement()];
const actions = bubbles.map(deferBubble);
const entries = bubbles.map((target) => ({ target, contentRect: { width: 120, height: 45 } }));
observeSize(entries);
assert.equal(scheduled, 1);
assert.equal(bubbles[0].style.contentVisibility, undefined);
actions[1].destroy();
flush();
assert.equal(bubbles[0].style.contentVisibility, "auto");
assert.equal(bubbles[0].style.containIntrinsicSize, "auto 120px auto 45px");
assert.equal(bubbles[1].style.contentVisibility, undefined);
actions[0].destroy();
console.log("media cache tests passed");

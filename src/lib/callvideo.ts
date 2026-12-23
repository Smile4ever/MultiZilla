// The pictures of a video call between the window and a plugin (CallVideo.svelte): width
// and height as u32 little endian, then the RGBA pixels. The Signal plugin reads them the
// same way (plugins/signal/src/calls.rs, module video).

/** Largest picture the camera sends: as the plugin passes the other side's on. */
const MAX_W = 640;
const MAX_H = 480;

/** The size of a picture message, if it is whole. */
export function header(b: ArrayBuffer): [number, number] | null {
  if (b.byteLength < 8) return null;
  const v = new DataView(b);
  const w = v.getUint32(0, true);
  const h = v.getUint32(4, true);
  return w > 0 && h > 0 && b.byteLength === 8 + w * h * 4 ? [w, h] : null;
}

/** The size the camera's picture goes out at: within 640×480, the sides even (WebRTC wants that). */
export function fitPicture(w: number, h: number): [number, number] {
  const s = Math.min(1, MAX_W / w, MAX_H / h);
  const even = (x: number) => Math.max(2, Math.floor(x) & ~1);
  return [even(w * s), even(h * s)];
}

/** A picture message from the canvas's pixels. */
export function packPicture(w: number, h: number, rgba: Uint8ClampedArray): Uint8Array {
  const out = new Uint8Array(8 + rgba.length);
  const v = new DataView(out.buffer);
  v.setUint32(0, w, true);
  v.setUint32(4, h, true);
  out.set(rgba, 8);
  return out;
}

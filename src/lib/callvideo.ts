// The pictures of a video call between the window and a plugin (CallVideo.svelte), as u32
// little endian and then the RGBA pixels: width and height for the camera's, width, height
// and whose picture it is (a device of the call) for the others'. The Signal plugin reads
// and writes them the same way (plugins/signal/src/calls.rs, module video).

/** Largest picture the camera sends: as the plugin passes the other side's on. */
const MAX_W = 640;
const MAX_H = 480;

/** Where the pixels start in a picture from the plugin. */
export const IN_HEADER = 12;

/** Size and device of a picture from the plugin, if it is whole. */
export function header(b: ArrayBuffer): [number, number, number] | null {
  if (b.byteLength < IN_HEADER) return null;
  const v = new DataView(b);
  const w = v.getUint32(0, true);
  const h = v.getUint32(4, true);
  return w > 0 && h > 0 && b.byteLength === IN_HEADER + w * h * 4 ? [w, h, v.getUint32(8, true)] : null;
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

import { describe, expect, it } from "vitest";
import { fitPicture, header, packPicture } from "./callvideo";

describe("a video call's pictures", () => {
  it("go out within 640×480 with even sides", () => {
    expect(fitPicture(1280, 720)).toEqual([640, 360]);
    expect(fitPicture(480, 640)).toEqual([360, 480]);
    expect(fitPicture(321, 241)).toEqual([320, 240]);
  });

  it("carry their size in front", () => {
    const px = new Uint8ClampedArray(4 * 2 * 4).fill(7);
    const msg = packPicture(4, 2, px);
    expect(Array.from(msg.slice(0, 8))).toEqual([4, 0, 0, 0, 2, 0, 0, 0]);
  });

  it("from the plugin say whose they are", () => {
    const b = new Uint8Array(12 + 4 * 2 * 4);
    const v = new DataView(b.buffer);
    v.setUint32(0, 4, true);
    v.setUint32(4, 2, true);
    v.setUint32(8, 77, true);
    expect(header(b.buffer)).toEqual([4, 2, 77]);
    expect(header(b.buffer.slice(0, b.length - 1))).toBeNull();
  });
});

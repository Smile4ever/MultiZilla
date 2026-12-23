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
    expect(header(msg.buffer as ArrayBuffer)).toEqual([4, 2]);
    expect(header(msg.buffer.slice(0, msg.length - 1) as ArrayBuffer)).toBeNull();
  });
});

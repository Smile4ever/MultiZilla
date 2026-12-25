// Which emoji the system's font can draw. Android's font lags behind Unicode: a newer emoji
// shows as an empty box, and a newer sequence (joined with ZWJ) falls apart into its pieces,
// two or three pictures side by side. The picker leaves those out there. On a canvas, an emoji
// the font has is one coloured picture about as wide as 😀; a box has no colour, and a sequence
// that fell apart is much wider.

const SIZE = 24;
let ctx: CanvasRenderingContext2D | null | undefined;
let reference = 0;
const known = new Map<string, boolean>();

function canvas(): CanvasRenderingContext2D | null {
  if (ctx !== undefined) return ctx;
  const c = document.createElement("canvas");
  c.width = SIZE * 4;
  c.height = SIZE * 2;
  ctx = c.getContext("2d", { willReadFrequently: true });
  if (ctx) {
    ctx.font = `${SIZE}px sans-serif`;
    ctx.textBaseline = "top";
    reference = ctx.measureText("😀").width || SIZE;
  }
  return ctx;
}

/** Whether `emoji` shows as one coloured picture. Without a canvas: true (show everything). */
export function emojiSupported(emoji: string): boolean {
  const hit = known.get(emoji);
  if (hit !== undefined) return hit;
  const c = canvas();
  let ok = true;
  if (c) {
    if (c.measureText(emoji).width > reference * 1.4) {
      ok = false;
    } else {
      c.clearRect(0, 0, c.canvas.width, c.canvas.height);
      c.fillText(emoji, 0, 0);
      const px = c.getImageData(0, 0, SIZE * 2, SIZE * 2).data;
      ok = false;
      for (let i = 0; i < px.length; i += 4) {
        // some pixel that is neither grey nor see-through: colour, so a real emoji
        if (px[i + 3] > 0 && (Math.abs(px[i] - px[i + 1]) > 16 || Math.abs(px[i + 1] - px[i + 2]) > 16)) {
          ok = true;
          break;
        }
      }
    }
  }
  known.set(emoji, ok);
  return ok;
}

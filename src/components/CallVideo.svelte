<script lang="ts">
  // A video call's pictures, under the call bar: the other side's large, your camera small in
  // its corner. The plugin hands them over a WebSocket on this computer (the call's
  // video_url): "<url>/in" brings the other side's pictures, "<url>/out" takes the camera's.
  // Each picture is width and height (u32, little endian) followed by its RGBA pixels.
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { header, packPicture, fitPicture } from "../lib/callvideo";

  let { url, camera, remote }: { url: string; camera: boolean; remote: boolean } = $props();
  let theirs: HTMLCanvasElement;
  let mine: HTMLVideoElement;

  // the other side's pictures, while its camera is on
  $effect(() => {
    if (!remote) return;
    const ws = new WebSocket(`${url}/in`);
    ws.binaryType = "arraybuffer";
    ws.onmessage = (e) => {
      const b = e.data as ArrayBuffer;
      const size = header(b);
      if (!size) return;
      const [w, h] = size;
      if (theirs.width !== w) theirs.width = w;
      if (theirs.height !== h) theirs.height = h;
      theirs.getContext("2d")?.putImageData(new ImageData(new Uint8ClampedArray(b, 8), w, h), 0, 0);
    };
    ws.onerror = () => store.error(t("The call's video didn't arrive: no connection with the plugin."));
    return () => ws.close();
  });

  // your camera, while it's on: shown small, and about 15 pictures a second to the plugin
  $effect(() => {
    if (!camera) return;
    let stopped = false;
    let stream: MediaStream | null = null;
    let ws: WebSocket | null = null;
    let timer: ReturnType<typeof setInterval> | undefined;
    (async () => {
      try {
        stream = await navigator.mediaDevices.getUserMedia({ video: { width: { ideal: 640 }, height: { ideal: 480 }, frameRate: { ideal: 15 } }, audio: false });
      } catch (e) {
        if (!stopped) store.error(t("The camera didn't start: {err}", { err: String((e as Error)?.message ?? e) }));
        return;
      }
      if (stopped) {
        stream.getTracks().forEach((tr) => tr.stop());
        return;
      }
      mine.srcObject = stream;
      await mine.play().catch(() => {}); // muted: nothing stops it but a closed call
      ws = new WebSocket(`${url}/out`);
      ws.binaryType = "arraybuffer";
      ws.onerror = () => store.error(t("Your camera's pictures didn't go out: no connection with the plugin."));
      const canvas = document.createElement("canvas");
      const ctx = canvas.getContext("2d", { willReadFrequently: true });
      timer = setInterval(() => {
        // a slow connection: skip pictures instead of piling them up
        if (!ws || !ctx || ws.readyState !== WebSocket.OPEN || ws.bufferedAmount > 2_000_000) return;
        if (!mine.videoWidth || !mine.videoHeight) return;
        const [w, h] = fitPicture(mine.videoWidth, mine.videoHeight);
        if (canvas.width !== w) canvas.width = w;
        if (canvas.height !== h) canvas.height = h;
        ctx.drawImage(mine, 0, 0, w, h);
        ws.send(packPicture(w, h, ctx.getImageData(0, 0, w, h).data));
      }, 66);
    })();
    return () => {
      stopped = true;
      clearInterval(timer);
      ws?.close();
      stream?.getTracks().forEach((tr) => tr.stop());
      if (mine) mine.srcObject = null;
    };
  });
</script>

<div class="video" class:only-mine={!remote}>
  <canvas bind:this={theirs} class="theirs" class:hidden={!remote} aria-label={t("The other side's camera")}></canvas>
  {#if !remote}<span class="still">{t("The other side's camera is off.")}</span>{/if}
  <video bind:this={mine} class="mine" class:hidden={!camera} muted playsinline aria-label={t("Your camera")}></video>
</div>

<style>
  .video { position: relative; width: 100%; display: flex; justify-content: center; align-items: center; background: #000; border-radius: 4px; min-height: 120px; }
  .theirs { max-width: 100%; max-height: min(45vh, 480px); display: block; }
  .still { color: #ccc; padding: 24px; }
  .mine { position: absolute; right: 8px; bottom: 8px; width: 22%; max-width: 180px; min-width: 96px; border: 1px solid #fff8; border-radius: 4px; transform: scaleX(-1); }
  .hidden { display: none; }
</style>

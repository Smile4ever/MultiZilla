<script lang="ts">
  // A video call's pictures, under the call bar: the others' large (one tile each in a group
  // call), your camera small in the corner. The plugin hands them over a WebSocket on this
  // computer (the call's video_url): "<url>/in" brings the others' pictures, each with whose
  // it is, "<url>/out" takes the camera's (see lib/callvideo.ts).
  import type { CallTile } from "../lib/api";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { header, packPicture, fitPicture, IN_HEADER } from "../lib/callvideo";

  // tiles: a group call's cameras that are on (with names); a call with one person has none
  let { url, camera, remote, tiles = [] }: { url: string; camera: boolean; remote: boolean; tiles?: CallTile[] } = $props();
  let mine: HTMLVideoElement;
  // the devices whose pictures came, and their canvases
  let seen = $state<number[]>([]);
  const canvases: Record<number, HTMLCanvasElement> = {};
  // in a group call only the cameras that are on; with one person whatever comes
  const shown = $derived(tiles.length ? tiles.map((x) => x.demux) : seen);
  const nameOf = (demux: number) => tiles.find((x) => x.demux === demux)?.name ?? "";

  // the others' pictures, while a camera of theirs is on
  $effect(() => {
    if (!remote) return;
    const ws = new WebSocket(`${url}/in`);
    ws.binaryType = "arraybuffer";
    ws.onmessage = (e) => {
      const b = e.data as ArrayBuffer;
      const pic = header(b);
      if (!pic) return;
      const [w, h, demux] = pic;
      if (!seen.includes(demux)) seen = tiles.length ? [...seen, demux] : [demux];
      const cv = canvases[demux];
      if (!cv) return; // its tile appears with the next picture
      if (cv.width !== w) cv.width = w;
      if (cv.height !== h) cv.height = h;
      cv.getContext("2d")?.putImageData(new ImageData(new Uint8ClampedArray(b, IN_HEADER), w, h), 0, 0);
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

<div class="video" class:grid={shown.length > 1}>
  {#if remote}
    {#each shown as demux (demux)}
      <div class="tile">
        <canvas bind:this={canvases[demux]} class="theirs" aria-label={nameOf(demux) || t("The other side's camera")}></canvas>
        {#if nameOf(demux)}<span class="name">{nameOf(demux)}</span>{/if}
      </div>
    {/each}
  {:else}<span class="still">{tiles.length || seen.length ? "" : t("The other side's camera is off.")}</span>{/if}
  <video bind:this={mine} class="mine" class:hidden={!camera} muted playsinline aria-label={t("Your camera")}></video>
</div>

<style>
  .video { position: relative; width: 100%; display: flex; justify-content: center; align-items: center; background: #000; border-radius: 4px; min-height: 120px; }
  .video.grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 4px; padding: 4px; }
  .tile { position: relative; display: flex; justify-content: center; }
  .theirs { max-width: 100%; max-height: min(45vh, 480px); display: block; }
  .grid .theirs { max-height: min(22vh, 240px); }
  .name { position: absolute; left: 6px; bottom: 4px; color: #fff; background: #0008; padding: 0 6px; border-radius: 3px; font-size: 0.9em; }
  .still { color: #ccc; padding: 24px; }
  .mine { position: absolute; right: 8px; bottom: 8px; width: 22%; max-width: 180px; min-width: 96px; border: 1px solid #fff8; border-radius: 4px; transform: scaleX(-1); }
  .hidden { display: none; }
</style>

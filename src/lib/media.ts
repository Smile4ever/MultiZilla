// The picture shown for a photo, sticker, video or GIF in a conversation or the shared media.
import { convertFileSrc } from "@tauri-apps/api/core";
import type { Media } from "./api";

/** URL for an <img>: the file itself for pictures, otherwise the thumbnail (a downloaded
 *  video is an mp4, which an <img> can't show). `preview` is first Telegram's blurry
 *  minithumbnail and becomes the sharp thumbnail once that is downloaded. */
export function picture(md: Media): string | null {
  const image = md.kind === "photo" || md.kind === "sticker" || !!md.mime?.startsWith("image/");
  const p = image ? (md.path ?? md.preview) : md.preview;
  if (!p) return null;
  return /^(https?:|data:)/.test(p) ? p : convertFileSrc(p);
}

/** Whether the web engine plays video and sound at all. Servo without a media backend (the
 *  experimental Servo engine) plays nothing: then MultiZilla opens them in the system's player. */
export const enginePlaysMedia: boolean = (() => {
  try {
    return document.createElement("video").canPlayType("video/mp4") !== "" ||
      document.createElement("audio").canPlayType("audio/mpeg") !== "";
  } catch {
    return true;
  }
})();

/** A downloaded file arrived: fill it in wherever the media shows it. */
export function fileArrived(media: Media[], id: string, path: string) {
  for (const md of media) {
    if (md.file === id) md.path = path;
    if (md.thumb === id) md.preview = path;
  }
}

const EXT: Record<string, string> = {
  "image/jpeg": "jpg", "image/png": "png", "image/gif": "gif", "image/webp": "webp", "image/heic": "heic",
  "video/mp4": "mp4", "video/webm": "webm", "video/quicktime": "mov", "audio/ogg": "ogg", "audio/mpeg": "mp3",
  "audio/mp4": "m4a", "audio/x-m4a": "m4a", "audio/wav": "wav", "application/pdf": "pdf", "application/x-tgsticker": "tgs",
};
const KIND_EXT: Record<string, string> = { photo: "jpg", video: "mp4", gif: "mp4", sticker: "webp", voice: "ogg", audio: "mp3" };

/** The extension a saved file gets: from its name, the file itself, its type or its kind. */
export function extOf(md: Media, path?: string | null): string {
  const from = (s: string | null | undefined) => s?.split(/[?#]/)[0].match(/\.([a-z0-9]{1,5})$/i)?.[1]?.toLowerCase();
  return from(md.name) ?? from(path) ?? (md.mime ? EXT[md.mime] : undefined) ?? KIND_EXT[md.kind] ?? "bin";
}

/** Save as…: a name with its extension, and the file type in the dialog (so it stays). */
export function saveOptions(md: Media, path: string | null | undefined, fallback: string) {
  const ext = extOf(md, path);
  const base = md.name || fallback;
  const defaultPath = /\.[a-z0-9]{1,5}$/i.test(base) ? base : `${base}.${ext}`;
  return { defaultPath, filters: [{ name: ext.toUpperCase(), extensions: [ext] }, { name: "*", extensions: ["*"] }] };
}

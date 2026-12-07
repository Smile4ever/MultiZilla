// Saving a conversation as a text file, in the style of a ChatZilla log (Ctrl+S, /save).
import { save } from "@tauri-apps/plugin-dialog";
import { api, type Message } from "./api";
import { store } from "./store.svelte";
import { t } from "./i18n.svelte";

const pad = (n: number) => String(n).padStart(2, "0");

function line(m: Message): string {
  const d = new Date(m.date * 1000);
  const when = `[${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}]`;
  const media = m.media.map((x) => `[${x.name || x.kind}]`).join(" ");
  const text = [m.text, media].filter(Boolean).join(" ");
  if (m.kind === "join") return `${when} -->| ${m.text || m.sender} ${t("joined")}`;
  if (m.kind === "part") return `${when} |<-- ${m.text || m.sender} ${t("left")}`;
  if (m.kind !== "msg") return `${when} === ${text}`;
  const reply = m.reply ? ` (↳ ${m.reply.sender}: ${m.reply.snippet})` : "";
  return `${when} <${m.sender}> ${text}${reply}`.replace(/\n/g, "\n    ");
}

export function asText(title: string, msgs: Message[]): string {
  return [`${t("Conversation with {name}", { name: title })} — MultiZilla`, "", ...msgs.map(line), ""].join("\n");
}

async function write(chat: string, msgs: Message[]) {
  const safe = store.title(chat).replace(/[\\/:*?"<>|]+/g, "_").slice(0, 80) || "chat";
  const path = await save({ defaultPath: `${safe}.txt`, filters: [{ name: t("Text"), extensions: ["txt"] }] });
  if (!path) return;
  await api.writeText(path, asText(store.title(chat), msgs));
  store.flash(t("Saved: {file}", { file: path }));
}

export async function saveConversation(chat: string) {
  store.confirm(
    t("Save the conversation with {name}: only the loaded messages, or the whole history (that can take a while)?", { name: store.title(chat) }),
    t("Loaded messages"),
    () => write(chat, store.messages[chat] ?? []),
    false,
    {
      text: t("Whole history"),
      run: async () => {
        store.flash(t("Loading the whole history…"));
        for (let i = 0; i < 400 && store.more[chat]; i++) await store.loadOlder(chat);
        await write(chat, store.messages[chat] ?? []);
      },
    },
  );
}

<script lang="ts">
  import { isDc, netName } from "../lib/api";
  // Above a chat: photo, name, kind and network; the main facts (members, online, admins,
  // link — or for a person: username, phone, last seen); buttons (shared media, members,
  // topics, manage); the pinned message (click to jump to it) and the description (click
  // to read all of it).
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { command } from "../lib/commands";
  import { store, MAP } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import Avatar from "./Avatar.svelte";
  import { prettyBirthday } from "../lib/contacts";

  /** bar: Android's bar at the top (App.svelte) holds it: photo, name, one line of facts, and
   *  only the buttons you need at hand; the others are in the ⋮ menu */
  let { chat, bar = false }: { chat: string; bar?: boolean } = $props();
  const base = $derived(chat.split("~")[0]);
  const c = $derived(store.chats[base]);
  const f = $derived(store.facts[base] ?? {});
  const topic = $derived(chat.includes("~"));
  const pinned = $derived(store.pinnedIn(chat));
  const kinds: Record<string, string> = { private: /* i18n */ "private", group: /* i18n */ "group", channel: /* i18n */ "channel", bot: /* i18n */ "bot" };
  let longDesc = $state(false);
  const isGroup = $derived(c?.kind === "group" || c?.kind === "channel");
  const admin = $derived(f.role === "owner" || f.role === "admin");
  const person = $derived(c?.kind === "private" || c?.kind === "bot");
  // linked Google contact: address, birthday, work, e-mail
  const g = $derived(store.links[base]);

  const members = () => store.toggleMembers();

  /** Android: the line under the name */
  const facts = $derived.by(() => {
    const typing = store.typing[chat];
    if (typing) return t("{name} is typing…", { name: typing.name });
    const seen = person ? (c?.online ? t("online") : f.seen) : f.members ? t("{n} members", { n: f.members }) : "";
    return [topic ? c?.title : "", seen, c ? netName[c.net] : "", c?.muted ? t("muted") : ""].filter(Boolean).join(" · ");
  });
  /** Android: a tap on the name says more: who someone is, or who is in the group */
  async function about() {
    if (person) {
      const r = await store.run<Record<string, unknown>>("whois", base);
      if (r) { store.whois = r; store.panel = "whois"; }
    } else if (c?.kind === "group" || f.can_members) {
      store.panel = "members";
    } else store.panel = "shared";
  }
</script>

{#snippet calls(text: boolean)}
  {#if c && isDc(c.net)}<button onclick={() => command(chat, "/call")} title={t("Voice or video call, in Discord's own window")}>📞{#if text}<span class="txt"> {t("Call")}</span>{/if}</button>
  {:else if c && ((person && store.pluginCan(c.net, "call")) || (isGroup && store.pluginCan(c.net, "group_call")))}<button onclick={() => command(chat, "/call")} disabled={!!store.call && store.call.state !== "ended"} title={t("Call (sound only)")}>📞{#if text}<span class="txt"> {t("Call")}</span>{/if}</button>
    {#if store.pluginCan(c.net, "video_call")}<button onclick={() => command(chat, "/call video")} disabled={!!store.call && store.call.state !== "ended"} title={t("Video call")}>📹{#if text}<span class="txt"> {t("Video call")}</span>{/if}</button>{/if}{/if}
{/snippet}

{#if c && bar}
  <button class="who" onclick={about}>
    <Avatar name={c.title} photo={c.photo} size={38} online={c.online} />
    <span class="facts">
      <span class="title">{topic ? store.title(chat).split("›").pop()?.trim() : c.title}</span>
      <span class="sub">{facts}</span>
    </span>
  </button>
  <div class="icons">
    {@render calls(false)}
    <button onclick={() => { store.searchIn = chat; store.panel = "search"; }} title={t("Search in this chat (Ctrl+F)")}>🔍</button>
  </div>
{:else if c && store.config.show_header !== false}
  <header class="head">
    <Avatar name={c.title} photo={c.photo} size={store.narrow ? 32 : 40} online={c.online} />
    <div class="facts">
      <div class="title">{c.title}{#if topic} <span class="muted">› {store.title(chat).split("›").pop()}</span>{/if}</div>
      <div class="line">
        <span class="lab">{t(kinds[c.kind] ?? c.kind)}</span>
        {#if c.username}<span class="val">@{c.username}</span>{/if}
        {#if c.server}<span class="lab">{t("Server")}</span><span class="val">{c.server}</span>{/if}
        <span class="lab">{t("Network")}</span><span class="val">{netName[c.net]}</span>
        {#if f.members}<span class="lab">{t("Members")}</span><span class="val">{f.members}</span>{/if}
        {#if f.online}<span class="lab">{t("Online")}</span><span class="val">{f.online}</span>{/if}
        {#if f.admins}<span class="lab">{t("Admins")}</span><span class="val">{f.admins}</span>{/if}
        {#if person && f.phone}<span class="lab">{t("Phone")}</span><span class="val selectable">{f.phone}</span>{/if}
        {#if person && (c.online || f.seen)}<span class="val">{c.online ? t("online") : f.seen}</span>{/if}
        {#if f.link}<button class="val link" onclick={() => openUrl(f.link!)} title={f.link}>{t("link")}</button>{/if}
        {#if c.muted}<span class="val">{t("muted")}</span>{/if}
      </div>
      {#if g && !store.narrow}
        <div class="line">
          {#if g.addresses[0]}<span class="lab">{t("Address")}</span><button class="val link" onclick={() => store.addTab(MAP)}>{g.addresses[0].text}</button>{/if}
          {#if g.birthday}<span class="lab">{t("Birthday")}</span><span class="val">{prettyBirthday(g.birthday)}</span>{/if}
          {#if g.org}<span class="lab">{t("Work")}</span><span class="val">{g.org}</span>{/if}
          {#if g.emails[0]}<span class="lab">{t("E-mail")}</span><span class="val selectable">{g.emails[0]}</span>{/if}
        </div>
      {/if}
      {#if (f.description || f.bio) && !store.narrow}
        <button class="line desc" class:long={longDesc} onclick={() => (longDesc = !longDesc)}>{f.description || f.bio}</button>
      {/if}
      {#if pinned}
        <button class="line pinned" title={pinned.text} onclick={() => store.jumpTo(chat, pinned.id)}>📌 <b>{pinned.sender}:</b> {pinned.text || pinned.media[0]?.kind}</button>
      {/if}
    </div>
    <div class="tools">
      <!-- a phone: only the icon (the text is the button's title) -->
      {@render calls(true)}
      <button onclick={() => (store.panel = "shared")} title={t("Photos, videos, files and links of this chat")}><span class="ico">🖼</span><span class="txt">{t("Shared media")}</span></button>
      {#if c.forum && !topic}<button onclick={() => (store.panel = "topics")} title={t("Topics")}><span class="ico">#</span><span class="txt">{t("Topics")}</span></button>{/if}
      {#if isGroup}<button class:on={store.showMembers && !store.small} onclick={members} title={t("Members")}><span class="ico">👥</span><span class="txt">{t("Members")}</span></button>{/if}
      {#if isGroup && admin}<button onclick={() => { store.managing = base; store.panel = "manage"; }} title={t("Manage")}><span class="ico">⚙</span><span class="txt">{t("Manage")}</span></button>{/if}
      <button onclick={() => { store.searchIn = chat; store.panel = "search"; }} title={t("Search in this chat (Ctrl+F)")}>🔍</button>
    </div>
  </header>
{/if}

<style>
  .head { display: flex; gap: 10px; align-items: center; padding: 6px 10px; background: var(--header-bg); border-bottom: 1px solid var(--sep); }
  .facts { min-width: 0; flex: 1; }
  .title { font-weight: 600; font-size: 1.15em; color: var(--header-lab); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line { display: flex; flex-wrap: wrap; gap: 4px; align-items: center; margin-top: 2px; font-size: 0.92rem; }
  .lab { color: var(--header-lab); font-weight: 600; }
  .val { background: var(--header-val); padding: 0 6px; border-radius: 3px; border: 0; font-size: 0.92rem; }
  .link { color: var(--link); cursor: pointer; }
  button.line { display: block; width: 100%; text-align: left; border: 0; background: none; padding: 0; border-radius: 0; color: var(--header-lab); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  button.line:hover { text-decoration: underline; background: none !important; }
  .desc.long { white-space: pre-wrap; }
  .tools { display: flex; gap: 4px; flex-wrap: wrap; justify-content: flex-end; max-width: 45%; }
  .tools button { padding: 2px 8px; font-size: 0.92rem; }
  .tools button.on { background: var(--select); border-color: var(--accent); }
  .ico { display: none; }
  /* a phone: one line of facts without their labels, the buttons as icons beside the name */
  @media (max-width: 700px) {
    .head { gap: 8px; padding: 4px 8px; }
    .title { font-size: 1.05em; }
    .lab { display: none; }
    .line { flex-wrap: nowrap; overflow: hidden; white-space: nowrap; }
    .tools { flex-wrap: nowrap; max-width: none; }
    .tools button { padding: 4px 8px; }
    .ico { display: inline; }
    .txt { display: none; }
  }
  /* in Android's bar: plain icons, as other phone apps have them, each big enough for a finger */
  .who { flex: 1; min-width: 0; display: flex; align-items: center; gap: 10px; min-height: 52px; padding: 4px 6px; border: 0; border-radius: 0; background: none !important; text-align: left; }
  .who .title, .sub { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 0.8rem; color: var(--header-lab); opacity: 0.8; }
  .icons { flex: none; display: flex; }
  .icons button { border: 0; background: none; min-width: 44px; min-height: 48px; padding: 0; font-size: 1.15rem; border-radius: 22px; }
  .icons button:active { background: var(--select); }
</style>

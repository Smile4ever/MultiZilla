<script lang="ts">
  // The friends map: contacts with an address on an OpenStreetMap map (Leaflet). Blue:
  // Telegram friends; grey: other contacts. Addresses go once to OpenStreetMap's
  // Nominatim (at most one per second) and are remembered in geocache.json.
  import { onMount } from "svelte";
  import { store } from "../lib/store.svelte";
  import { t } from "../lib/i18n.svelte";
  import { api } from "../lib/api";
  import type { Contact } from "../lib/contacts";

  let el: HTMLDivElement;
  let status = $state("");
  let stopped = false;
  const key = (a: string) => a.replace(/\n/g, ", ").split(/\s+/).join(" ").toLowerCase();

  function loadLeaflet(): Promise<any> {
    const w = window as any;
    if (w.L) return Promise.resolve(w.L);
    return new Promise((ok, fail) => {
      const css = document.createElement("link");
      css.rel = "stylesheet";
      css.href = "/leaflet/leaflet.css";
      document.head.appendChild(css);
      const s = document.createElement("script");
      s.src = "/leaflet/leaflet.js";
      s.onload = () => ok(w.L);
      s.onerror = fail;
      document.head.appendChild(s);
    });
  }

  onMount(() => {
    let map: any;
    (async () => {
      const L = await loadLeaflet();
      map = L.map(el).setView([50.85, 4.35], 7);
      L.tileLayer("https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png", { maxZoom: 19, attribution: "© OpenStreetMap contributors" }).addTo(map);
      const cache: Record<string, [number, number] | null> = (await api.storeGet<Record<string, [number, number] | null>>("geocache")) ?? {};
      const friends = new Map<Contact, string>();
      for (const [k, c] of Object.entries(store.links)) friends.set(c, k);
      const points: [number, number][] = [];
      const todo: { c: Contact; a: { label: string; text: string } }[] = [];
      const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
      const add = (c: Contact, a: { label: string; text: string }, ll: [number, number]) => {
        const chat = friends.get(c);
        const m = L.circleMarker(ll, { radius: 7, color: chat ? "#1f5fbf" : "#777", fillOpacity: 0.8 }).addTo(map);
        const div = document.createElement("div");
        div.innerHTML = `<b>${esc(c.name)}</b><br>${a.label ? `${esc(a.label)}: ` : ""}${esc(a.text)}${c.phones[0] ? `<br>${esc(c.phones[0])}` : ""}`;
        if (chat) {
          const b = document.createElement("a");
          b.href = "#";
          b.textContent = t("Open chat");
          b.onclick = (e) => { e.preventDefault(); store.addTab(chat); };
          div.append(document.createElement("br"), b);
        }
        m.bindPopup(div);
        points.push(ll);
      };
      for (const c of store.contacts)
        for (const a of c.addresses) {
          const hit = cache[key(a.text)];
          if (hit) add(c, a, hit);
          else if (hit === undefined) todo.push({ c, a });
        }
      if (points.length) map.fitBounds(points, { padding: [30, 30], maxZoom: 13 });
      let n = 0;
      for (const { c, a } of todo) {
        if (stopped) break;
        status = t("Looking up addresses on OpenStreetMap: {n} of {total}…", { n: ++n, total: todo.length });
        try {
          const ll = await api.geocode(a.text.replace(/\n/g, ", "));
          cache[key(a.text)] = ll;
          if (ll) add(c, a, ll);
          await api.storeSet("geocache", cache);
        } catch {
          /* network error: try again next time */
        }
      }
      status = todo.length ? t("{n} addresses looked up.", { n }) : "";
    })().catch((e) => store.error(String(e)));
    return () => { stopped = true; map?.remove(); };
  });
</script>

<div class="map">
  <div bind:this={el} class="leaflet"></div>
  <div class="foot"><span class="key"><i class="blue"></i> {t("Telegram friends")} <i class="grey"></i> {t("Other contacts")}</span><span class="muted">{status}</span></div>
</div>

<style>
  /* fills its tab */
  .map { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; }
  .leaflet { flex: 1; }
  .foot { display: flex; justify-content: space-between; padding: 4px 10px; font-size: 0.92rem; }
  .key i { display: inline-block; width: 10px; height: 10px; border-radius: 50%; margin: 0 4px 0 10px; }
  .blue { background: #1f5fbf; }
  .grey { background: #777; }
</style>

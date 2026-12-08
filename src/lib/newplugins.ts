// A plugin that the user (or another program) put in the plugins folder only runs once the
// user said yes to it. These are the rules for which one to ask about next; the question
// itself is store.askNewPlugins().
import type { PluginInfo } from "./api";

/** The plugins still to ask about, in the order they were found. `skipped`: shown already
 * in this session ("Not now", Esc), asked again at the next start. */
export function pending(plugins: PluginInfo[], skipped: ReadonlySet<string>): PluginInfo[] {
  return plugins.filter((p) => p.new && p.origin === "user" && !p.account_of && !p.decided && !skipped.has(p.id));
}

/** It needs a login before it is of use: then "Activate and add an account". */
export function needsAccount(p: PluginInfo): boolean {
  return p.settings.length > 0;
}

/** What config.json's "plugins" holds, rebuilt from the list Rust gives: a decision only
 * where there is one (so that saving never turns "not asked yet" into "no"), and extra
 * accounts that are gone, gone. */
export function pluginsConfig(old: Record<string, unknown>, list: PluginInfo[]): Record<string, unknown> {
  const all: Record<string, unknown> = { ...old };
  for (const p of list) {
    if (!p.settings.length && !p.decided) continue;
    const before = (all[p.id] as Record<string, unknown> | undefined) ?? {};
    const { enabled: _, ...rest } = before;
    all[p.id] = p.decided ? { ...rest, enabled: p.enabled, settings: p.values } : { ...rest, settings: p.values };
  }
  for (const k of Object.keys(all)) {
    const extraGone = !list.some((p) => p.id === k) && list.some((p) => !p.account_of && new RegExp(`^${p.id}-\\d+$`).test(k));
    if (extraGone) delete all[k];
  }
  return all;
}

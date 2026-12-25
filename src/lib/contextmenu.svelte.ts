// One right-click menu for the whole window. Never the browser's own menu (Back, Reload,
// Inspect…): where MultiZilla has no menu of its own, text fields get the edit menu and
// selected text "Copy", as in the Python version; elsewhere nothing happens.
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { label } from "./i18n.svelte";

export type MenuItem = { text: string; run: () => void; disabled?: boolean; bold?: boolean } | "-";

class ContextMenu {
  items = $state<MenuItem[]>([]);
  x = $state(0);
  y = $state(0);
  open = $state(false);
  /** a menu of the menu bar is open (Android's back button closes it first) */
  bar = $state(false);
}

export const ctx = new ContextMenu();

export function menu(e: MouseEvent, items: MenuItem[]) {
  e.preventDefault();
  e.stopPropagation();
  ctx.items = items;
  ctx.x = e.clientX;
  ctx.y = e.clientY;
  ctx.open = true;
}

type Field = HTMLInputElement | HTMLTextAreaElement;
const TEXT_INPUTS = ["text", "search", "url", "email", "tel", "password", "number", ""];

function fieldOf(target: EventTarget | null): Field | null {
  const el = target instanceof Element ? target.closest("input, textarea") : null;
  if (el instanceof HTMLTextAreaElement) return el;
  if (el instanceof HTMLInputElement && TEXT_INPUTS.includes(el.type)) return el;
  return null;
}

/** Replaces a..b in a text field, as typing would (undo keeps working). */
function put(field: Field, a: number, b: number, text: string) {
  field.focus();
  field.setSelectionRange(a, b);
  if (!document.execCommand("insertText", false, text)) {
    field.setRangeText(text, a, b, "end");
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }
}

/** "Copy" for the selected text, to put in front of a menu of its own. */
export function copySelection(): MenuItem[] {
  const sel = (window.getSelection()?.toString() ?? "").trim();
  return sel ? [{ text: label("&Copy"), run: () => void writeText(sel) }, "-"] : [];
}

/** For the whole window (svelte:window oncopy): a selection outside text fields is copied
 *  without the space or line break at its ends (the gap to the next message and the like). */
export function trimCopy(e: ClipboardEvent) {
  if (fieldOf(e.target) || !e.clipboardData) return;
  const sel = window.getSelection()?.toString() ?? "";
  const trimmed = sel.trim();
  if (!trimmed || trimmed === sel) return;
  e.clipboardData.setData("text/plain", trimmed);
  e.preventDefault();
}

/** For the whole window (svelte:window oncontextmenu): runs when no component showed a menu. */
export function fallbackMenu(e: MouseEvent) {
  if (e.defaultPrevented) return;
  e.preventDefault();
  const field = fieldOf(e.target);
  if (!field) {
    const items = copySelection();
    if (items.length) menu(e, items.slice(0, 1));
    return;
  }
  menu(e, editItems(field));
}

/** Undo / Cut / Copy / Paste / Select all for a text field (also below the spelling items). */
export function editItems(field: Field): MenuItem[] {
  field.focus();
  const a = field.selectionStart ?? 0;
  const b = field.selectionEnd ?? 0;
  const chosen = field.value.slice(a, b);
  const secret = field instanceof HTMLInputElement && field.type === "password";
  const locked = field.readOnly || field.disabled;
  return [
    { text: label("&Undo"), run: () => { field.focus(); document.execCommand("undo"); }, disabled: locked },
    "-",
    { text: label("Cu&t"), run: async () => { await writeText(chosen); put(field, a, b, ""); }, disabled: !chosen || secret || locked },
    { text: label("&Copy"), run: () => void writeText(chosen), disabled: !chosen || secret },
    { text: label("&Paste"), run: async () => put(field, a, b, (await readText()) ?? ""), disabled: locked },
    "-",
    { text: label("Select &all"), run: () => { field.focus(); field.select(); }, disabled: !field.value },
  ];
}

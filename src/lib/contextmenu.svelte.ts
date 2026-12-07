// One right-click menu for the whole window.
export type MenuItem = { text: string; run: () => void; disabled?: boolean } | "-";

class ContextMenu {
  items = $state<MenuItem[]>([]);
  x = $state(0);
  y = $state(0);
  open = $state(false);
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

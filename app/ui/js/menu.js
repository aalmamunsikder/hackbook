// A menu that opens at a button, and a short explanation beside a control. Both lie above the page, so that the page can
// be drawn again without closing them.
import { esc, icon } from "./parts.js";

const place = () => document.getElementById("app"), frame = () => document.getElementById("window").getBoundingClientRect();
const EDGE = 12;                       // to the edge of the window

let open = null;                       // closes the open menu
export const menuIsOpen = () => !!open;

/** Opens a menu below `anchor`, or above it if there is no room. `items`: [{id, title, detail}]. `chosen` gets the check
 * mark. `end`: the right edges are in one line, and not the left ones. Gives the id, or null if nothing was chosen. */
export function openMenu(anchor, items, { label, chosen, end = false }) {
  open?.(null);
  hideHint();
  return new Promise((resolve) => {
    const pick = chosen !== undefined, veil = document.createElement("div");
    veil.className = "veil";
    veil.innerHTML = `<div class="picks ${pick ? "marked" : ""}" role="menu" aria-label="${esc(label)}">${items.map((one) =>
      `<button role="${pick ? "menuitemradio" : "menuitem"}" ${pick ? `aria-checked="${one.id === chosen}"` : ""} tabindex="-1">${pick ? icon("check", 14, 2.2) : ""}<span><b>${esc(one.title)}</b>${one.detail ? `<small>${esc(one.detail)}</small>` : ""}</span></button>`).join("")}</div>`;
    const menu = veil.firstElementChild, all = [...menu.children];

    const close = (id) => {
      if (open !== close) return;
      open = null;
      veil.remove();
      anchor.setAttribute("aria-expanded", "false");
      if (anchor.isConnected) anchor.focus({ preventScroll: true });
      resolve(id);
    };
    const to = (at) => all[(at + all.length) % all.length].focus({ preventScroll: true });

    veil.addEventListener("click", (e) => {
      if (e.detail > 1) return;        // the second click of a double click that has opened the menu
      const at = all.indexOf(e.target.closest("button"));
      if (at >= 0) close(items[at].id);
      else if (!menu.contains(e.target)) close(null);
    });
    veil.addEventListener("mousemove", (e) => e.target.closest("button")?.focus({ preventScroll: true }));
    veil.addEventListener("keydown", (e) => {
      const at = all.indexOf(document.activeElement);
      const go = { ArrowDown: () => to(at + 1), ArrowUp: () => to(at - 1), Home: () => to(0), End: () => to(-1), Escape: () => close(null), Tab: () => close(null) }[e.key];
      if (go || (e.key === "Enter" && e.repeat)) {
        e.preventDefault();
        e.stopPropagation();
        go?.();
      } else if (e.ctrlKey || e.metaKey || e.altKey || /^F\d+$/.test(e.key)) close(null);     // a shortcut can open a sheet
    });

    open = close;
    place().append(veil);
    const at = anchor.getBoundingClientRect(), box = menu.getBoundingClientRect(), edge = frame();
    const left = end ? at.right - box.width : at.left - 5, below = at.bottom + 1;
    menu.style.left = `${Math.max(edge.left + EDGE, Math.min(left, edge.right - EDGE - box.width))}px`;
    menu.style.top = `${below + box.height > edge.bottom - EDGE ? Math.max(edge.top + EDGE, at.top - 1 - box.height) : below}px`;
    anchor.setAttribute("aria-expanded", "true");
    to(Math.max(0, items.findIndex((one) => one.id === chosen)));
  });
}

let hint = null;                       // {box, anchor}
export function hideHint() {
  hint?.box.remove();
  hint = null;
}
/** The control that the open explanation belongs to, or null. */
export const hintAt = () => hint?.anchor ?? null;

/** Says beside `anchor` why it can't be used now. It goes away with the next press or key. The caller tells the text to
 * screen readers. */
export function showHint(anchor, title, detail) {
  hideHint();
  const box = document.createElement("div");
  box.className = "hint";
  box.setAttribute("aria-hidden", "true");
  box.innerHTML = `<b>${esc(title)}</b><p>${esc(detail)}</p>`;
  place().append(box);
  const at = anchor.getBoundingClientRect(), { width, height } = box.getBoundingClientRect(), edge = frame(), gap = 20;
  box.style.left = `${Math.min(at.right + 32, edge.right - EDGE) - width}px`;
  box.style.top = `${at.top - gap - height < edge.top + EDGE ? at.bottom + gap : at.top - gap - height}px`;
  hint = { box, anchor };
}
for (const type of ["mousedown", "keydown", "wheel", "resize"]) addEventListener(type, hideHint, true);

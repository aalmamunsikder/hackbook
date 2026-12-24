// Shared building blocks. They return HTML strings; text from data goes through esc().
import { GLYPHS } from "./icons.js";

export const esc = (v) => String(v).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);

export function icon(name, size = 18, weight = 1.7) {
  const w = Math.max(weight, 24 / size);
  const paths = GLYPHS[name].map(([mode, d]) => mode === "f"
    ? `<path d="${d}" fill="currentColor"/>`
    : `<path d="${d}" stroke="currentColor" stroke-width="${w}" stroke-linecap="round" stroke-linejoin="round"/>`);
  return `<svg class="i" width="${size}" height="${size}" viewBox="0 0 24 24" aria-hidden="true">${paths.join("")}</svg>`;
}

/** Orange triangle with a white mark. */
export const caution = (size = 20) => `<svg class="i" width="${size}" height="${size}" viewBox="0 0 24 24" aria-hidden="true"><path d="M10.3 3.600C11 2.300 13 2.300 13.700 3.600L22 18.700C22.700 20 21.800 21.500 20.300 21.500H3.700C2.200 21.500 1.300 20 2 18.700Z" fill="#f08a00"/><path d="M12 8.300V13.700" stroke="#fff" stroke-width="2.200" stroke-linecap="round"/><circle cx="12" cy="17.500" r="1.300" fill="#fff"/></svg>`;

export const heading = (title, sentence) => `<div class="head"><h2>${esc(title)}</h2><p>${esc(sentence)}</p></div>`;

/** `name` is a glyph, or "caution". */
export const note = (name, title, body, cls = "") => `<div class="note ${cls}">${name === "caution" ? caution() : icon(name, 20, 1.8)}<div><b>${esc(title)}</b><p>${esc(body)}</p></div></div>`;

/** [{title, body}] as a list in which one text is open at a time. Lists that are on screen together need different names. */
export const folds = (notes, name = "notes") => notes.map((n, i) => `<details name="${name}" ${i ? "" : "open"}><summary>${esc(n.title)}</summary><p>${esc(n.body)}</p></details>`).join("");

export const small = (text, tone = "") => `<small class="${tone}">${esc(text)}</small>`;
export const words = (title, detail, tone) => `<div><b>${esc(title)}</b>${small(detail, tone)}</div>`;
/** [{title, detail, value}] as rows that grow with their text. `from` is the first number, or nothing for no numbers. */
export const lines = (list, from) => `<div class="group lines" role="list">${list.map((l, i) => `<div class="row" role="listitem">${from ? `<span class="num">${from + i}</span>` : ""}${l.value?.length > 40 ? `<div><b>${esc(l.title)}</b>${small(l.detail)}<code>${esc(l.value)}</code></div>` : `${words(l.title, l.detail)}${l.value ? `<span class="value">${esc(l.value)}</span>` : ""}`}</div>`).join("")}</div>`;
export const infoRow = (name, size, title, detail, more = "") => `<div class="row"><span class="accent">${icon(name, size, 1.6)}</span>${words(title, detail)}${more}</div>`;
export const listing = new Intl.ListFormat("en-GB");

export const button = (label, kind = "", attrs = "") => `<button class="btn ${kind}" ${attrs}>${esc(label)}</button>`;

const MARK = { good: "check", care: "bang", bad: "cross" };
export const dot = (tone, big = false) => `<span class="dot ${tone} ${big ? "big" : ""}">${icon(MARK[tone], big ? 12 : 10, 3.2)}</span>`;

/** A native radio button drawn our way. Put it in a <label>. */
export const radio = (group, value, checked, label = "") => `<input class="hidden" type="radio" name="${group}" value="${esc(value)}" ${checked ? "checked" : ""} ${label ? `aria-label="${esc(label)}"` : ""}>`;

export const onPick = (el, group, act) => el.querySelectorAll(`[name="${group}"]`).forEach((i) => i.addEventListener("change", () => act(i.value)));

// ---------------------------------------------------------------- the PC picture
// Part areas on the 440 x 480 drawing. The exported sheet starts 20 to the left.
const TOWER = { cpu: [126, 92, 104, 104, 13], ram: [246, 75, 47, 126, 4], gpu: [40, 221, 274, 107, 7], drive: [130, 201, 87, 19, 3], drive2: [274, 357, 94, 65, 4], sound: [57, 205, 68, 14, 3], cable: [40, 158, 16, 24, 2], wifi: [40, 188, 16, 24, 2] };
const LAPTOP = { cpu: [20, 114, 210, 119, 8], gpu: [238, 129, 176, 88, 6], ram: [103, 238, 103, 51, 3], drive: [219, 238, 120, 23, 3], drive2: [219, 271, 120, 23, 3], cable: [9, 240, 27, 26, 3], wifi: [58, 236, 32, 46, 3], sound: [27, 304, 40, 92, 8], sound2: [373, 304, 40, 92, 8], battery: [78, 304, 283, 92, 6] };
/** Each kind of PC: its areas, and the names of its layers in art/. */
const KIND = { pc: TOWER, laptop: LAPTOP };
/** Report part kind -> areas in the picture. A tower has no second speaker. */
export const AREAS = { cpu: ["cpu"], gpu: ["gpu"], drive: ["drive", "drive2"], sound: ["sound", "sound2"], cable: ["cable"], wifi: ["wifi"] };
const TONE = { good: "#0a84ff", plain: "#0a84ff", care: "#ff9f0a", bad: "#ff453a" };
const fans = {};
export const loadArt = () => Promise.all([["pc", "fans"], ["laptop", "laptop-fans"]].map(async ([kind, file]) => { fans[kind] = await (await fetch(`art/${file}.svg`)).text(); }));
export const kindOf = (pc) => (pc?.laptop ? "laptop" : "pc");

/** The open PC, `kind` is "pc" or "laptop". `lit` = false starts with every part dimmed. */
export function tower(scale = 0.7, lit = true, kind = "pc") {
  const on = lit ? "on" : "", blades = fans[kind] ?? "";
  const parts = Object.entries(KIND[kind]).map(([k, [x, y, w, h]]) => {
    const p = 4, s = (n) => `${(n * scale).toFixed(2)}px`;
    return `<img class="lit ${on}" data-part="${k}" src="art/${kind}.webp" alt="" style="clip-path:inset(${s(y - p)} ${s(480 - (x + 20 + w + p))} ${s(510 - (y + h + p))} ${s(x + 20 - p)})">`;
  });
  return `<div class="tower" data-kind="${kind}" data-scale="${scale}" style="--k:${scale}"><img src="art/${kind}-dim.webp" alt="">${parts.join("")}${lit ? blades.replaceAll("data-part=", 'class="on" data-part=') : blades}<img src="art/${kind}-glass.webp" alt=""><div class="marks"></div></div>`;
}
/** Every area is lit, also those that no row of the report is about. */
export const allLit = (el) => el.querySelectorAll(".tower [data-part]").forEach((n) => n.classList.add("on"));
/** Lights up the given areas, for example ["cpu", "ram"]. */
export const lightUp = (el, areas) => areas.forEach((a) => el.querySelectorAll(`[data-part="${a}"]`).forEach((n) => n.classList.add("on")));
/** Outlines areas in the picture. The outline glides from the last place to the next. */
export function mark(el, wanted = [], tone = "good") {
  const box = el.querySelector(".marks"), { kind, scale } = el.querySelector(".tower").dataset, k = Number(scale);
  const areas = wanted.filter((a) => KIND[kind][a]);
  box.style.setProperty("--mark", TONE[tone]);
  while (box.children.length > areas.length) box.lastChild.remove();
  areas.forEach((a, i) => {
    const [x, y, w, h, r] = KIND[kind][a], m = box.children[i] ?? box.appendChild(document.createElement("i"));
    Object.assign(m.style, { left: `${(x + 17) * k}px`, top: `${(y - 3) * k}px`, width: `${(w + 6) * k}px`, height: `${(h + 6) * k}px`, borderRadius: `${(r + 3) * k}px` });
  });
}
export const spinFans = (el, on) => el.querySelector(".tower")?.classList.toggle("busy", on);

/** Ignores a second start while the first is still going. */
export function single(act) {
  let going = false;
  return async (...args) => {
    if (going) return;
    going = true;
    try { return await act(...args); } finally { going = false; }
  };
}

/** USB stick picture. `tone` is "silver" or "graphite". */
export const usbStick = (tone) => `<div class="usb"><img src="art/stick-${tone}.webp" alt="">${tone === "hdd" || tone === "ssd" ? "" : '<span class="led"></span>'}</div>`;
/** An external drive never looks like a stick. Kingston is silver in the demo. Nobody knows the colour of a real one. */
export const stickTone = (stick) => (stick.external ? (stick.ssd ? "ssd" : "hdd") : stick.id === "kingston" ? "silver" : "graphite");

/** Round macOS image. `name` = "" leaves the lettering out. */
export const badge = (id, name = "") => `<div class="badge" aria-hidden="true"><img src="art/${id}.webp" alt="">${name ? `<span><i>macOS</i>${esc(name)}</span>` : ""}</div>`;

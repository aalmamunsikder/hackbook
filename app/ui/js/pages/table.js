// The table in which the person chooses the USB ports. Rust decides what is possible and has all words:
// core/src/ports/table.rs. This file draws them, and sends every press back.
import * as core from "../core.js";
import { button, caution, esc, heading, icon, note, usbStick, words } from "../parts.js";
import { hideHint, hintAt, menuIsOpen, openMenu, showHint } from "../menu.js";

const still = matchMedia("(prefers-reduced-motion: reduce)");
/** The controllers of which the ports that the BIOS calls unused are on the screen. */
let unfolded = new Set();

// ---------------------------------------------------------------- what is on the screen
const keyOf = ({ controller, port }) => `${controller} ${port}`;
const SIGN = { now: "usb", before: "usb", nothing: "usb", builtIn: "cpu" };

/** With several controllers, two sockets can have the same name. A screen reader says which one it is. */
const spoken = (name, { place }, { controllers }) => {
  const isHome = (one) => [...one.rows, ...(one.unused?.rows ?? [])].some((row) => row.place.controller === place.controller);
  return esc(controllers.length > 1 ? `${name}, ${controllers.find(isHome).title}` : name);
};

function half(row, what, name, socket) {
  const one = row[what];
  if (!one) return `<span role="cell"><span class="dash" role="img" aria-label="No ${name}">–</span></span>`;
  return `<span role="cell"><button class="tick" role="checkbox" aria-checked="${one.on}" aria-label="${name}, ${socket}" ${one.locked ? 'aria-disabled="true"' : ""} data-half="${what}" data-same="${what} ${keyOf(row.place)}">${icon("check", 11, 3.4)}</button></span>`;
}

function rowOf(row, table) {
  const { plugs, longest_name: longest } = table, socket = spoken(row.name, row, table), own = spoken(`port ${row.place.port}`, row, table);
  const key = keyOf(row.place), plug = plugs.find((one) => one.id === row.plug).title;
  return `<div class="row socket ${row.on ? "" : "off"} ${row.lit ? "lit" : ""} ${row.seen}" role="row" data-same="row ${key}" data-place="${esc(JSON.stringify(row.place))}">
    <span class="sign" role="cell"><span role="img" aria-label="${esc(row.said)}">${row.care ? caution(18) : icon(SIGN[row.seen], 17, 1.7)}</span></span>
    <div class="what" role="cell"><div>
      <input type="text" class="name" value="${esc(row.name)}" title="${esc(row.name)}" maxlength="${longest}" aria-label="Name of ${own}" autocomplete="off" spellcheck="false" data-name data-same="name ${key}">
      <small class="${row.care ? "care" : ""}"><span>${esc(row.detail)}${row.note ? ". " : ""}</span>${row.note ? `<em>${esc(row.note)}</em>` : ""}</small></div>
      ${row.offer ? button(row.offer, "turn", `data-offer data-same="offer ${key}" aria-label="${esc(row.offer)}, ${socket}"`) : ""}</div>
    <span role="cell"><button class="plug" aria-haspopup="menu" aria-label="Plug of ${socket}: ${esc(plug)}" data-plug data-same="plug ${key}">${esc(plug)}${icon("updown", 14, 1.7)}</button></span>
    ${half(row, "usb2", "USB 2", socket)}${half(row, "usb3", "USB 3", socket)}</div>`;
}

const HEADS = '<div class="heads" role="row"><span role="columnheader" aria-label="State"></span><span role="columnheader">Socket</span><span role="columnheader">Plug</span><span role="columnheader">USB 2</span><span role="columnheader">USB 3</span></div>';
const select = `<button class="btn select" aria-haspopup="menu" data-select data-same="select">Select${icon("down", 13, 1.9)}</button>`;

/** The closed part at the end of a controller. */
function unusedPart(part, at, table) {
  const open = unfolded.has(at);
  return `<div class="row fold-row" role="row" data-same="unused ${at}"><div role="cell"><button aria-expanded="${open}" data-unused="${at}" data-same="unfold ${at}">${icon("next", 15, 1.9)}${words(part.title, open ? part.note : part.detail)}</button></div></div>
    ${open ? part.rows.map((row) => rowOf(row, table)).join("") : ""}`;
}

function controllerOf(one, at, table) {
  const several = table.controllers.length > 1;
  const over = `<div class="over"><h3>${esc(one.title)}</h3>${several ? `<small>${esc(one.detail)}</small>` : select}</div>`;
  if (one.closed) return `<section data-same="controller ${at}">${over}<div class="group"><div class="row closed"><span class="sign">${icon("info", 18, 1.8)}</span>${words(one.closed.title, one.closed.detail)}</div></div></section>`;
  const { rows, unused } = one;
  return `<section data-same="controller ${at}">${over}<div class="table" role="table" aria-label="${esc(one.title)}, ${esc(one.detail)}">${rows.length || unfolded.has(at) ? HEADS : ""}
    <div class="group" role="rowgroup">${rows.map((row) => rowOf(row, table)).join("")}${unused ? unusedPart(unused, at, table) : ""}</div></div></section>`;
}

const pictureOf = ({ used, of, title, detail }) => `<div class="taken"><b>${esc(title)}</b><span>${esc(detail)}</span>
  <div class="places" aria-hidden="true">${Array.from({ length: of }, (_, i) => `<i class="${i < used ? "on" : ""}"></i>`).join("")}</div></div>`;

export function tableView(page) {
  const { table, live } = page, several = table.controllers.length > 1;
  return `<div class="split by-hand ${several ? "several" : ""}">
    <div class="stage">${usbStick("silver")}${pictureOf(table.picture)}<div class="caption"><b>${esc(live.title)}</b>${esc(live.detail)}</div></div>
    <div class="side">${heading(page.title, page.body)}${several ? select : ""}
      ${page.note ? note("caution", page.note.title, page.note.detail) : ""}
      <div class="controllers">${table.controllers.map((one, at) => controllerOf(one, at, table)).join("")}</div></div></div>`;
}

/** A question of the table. The safe answer is the one of the Return key. */
export const askSheet = (app, { title, body, rows, notes, yes, no }) => app.sheet({
  title,
  body,
  html: `${rows.length ? `<div class="group turned-off" role="list" tabindex="0" aria-label="What turns off">${rows.map((row) => `<div class="row" role="listitem"><span class="accent">${icon("usb", 19, 1.7)}</span>${words(row.title, row.detail)}</div>`).join("")}</div>` : ""}${notes.map((text) => `<p class="aside">${esc(text)}</p>`).join("")}`,
  buttons: [{ label: yes, value: true }, { label: no, kind: "primary", value: false }],
  cancel: false,
});

// ---------------------------------------------------------------- changes
// Changes go to Rust one after the other. As long as one is on the way, or a menu is open, nothing is drawn: a page from
// before the change would turn a switch back for a moment. `newest` is the page that is drawn after that.
let line = Promise.resolve(), sending = 0, newest = null, draw = null;

/** All changes have arrived, also a name that was typed last. A device that does not answer can take long. */
export const settled = () => line;

/** A page from Rust. The interface can get an older one after a newer one. */
export function show(page) {
  if (page && page.number > (newest?.number ?? 0)) newest = page;
  if (newest && !sending && !menuIsOpen()) draw?.(newest);
}

function change(app, what) {
  sending++;
  tellUnsaved(app);
  const mine = line.then(async () => {
    try {
      const page = await core.choosePorts(app.state.pc.id, what);
      if (page && page.number > (newest?.number ?? 0)) newest = page;
    } finally {
      sending--;
      show(null);
      tellUnsaved(app);
    }
  });
  line = mine.catch(() => {});
  return mine;
}

// ---------------------------------------------------------------- the page
const nodeOf = (el, same) => [...el.querySelectorAll("[data-same]")].find((one) => one.dataset.same === same);
const isTyped = (field) => field.matches("[data-name]") && field.value !== field.getAttribute("value") && field.value !== field.dataset.sent;

/** The squares fill one after the other, from this one on. */
function fill(el, from) {
  if (still.matches) return;
  [...el.querySelectorAll(".places .on")].slice(from).forEach((one, i) => one.animate([{ offset: 0, backgroundColor: "var(--fill)" }], { duration: 240, delay: 40 * i, easing: "ease-out", fill: "backwards" }));
}

const litRow = ({ table }) => {
  const row = table.lit && table.controllers.flatMap((one) => one.rows).find((one) => one.lit);
  return row ? `${keyOf(row.place)} ${row.detail}` : "";
};
const toLit = (el, smooth) => el.querySelector(".socket.lit")?.scrollIntoView({ block: "nearest", behavior: smooth && !still.matches ? "smooth" : "auto" });

/** What would be lost if the window closed now: also a name that is only half typed, and a change without an answer yet. The
 * person can have left the page meanwhile. */
function tellUnsaved(app) {
  const { ports } = app.state, page = newest?.number > (ports?.number ?? 0) ? newest : ports;
  const typed = [...document.querySelectorAll("#page [data-name]")].some((field) => field.value !== field.getAttribute("value"));
  app.keepUnsaved(sending > 0 || !!page?.table?.touched || typed);
}

/** Draws a newer page, and keeps what the person is doing. */
function drawPage(el, app, page) {
  const { state } = app, old = state.ports;
  if (page.number <= old.number) return;
  state.ports = page;
  if (!page.table) {
    app.keepUnsaved(false);
    return app.redraw();
  }

  const at = el.contains(document.activeElement) ? document.activeElement : null;
  const had = at?.dataset.same ? { same: at.dataset.same, typed: isTyped(at) ? { value: at.value, start: at.selectionStart, end: at.selectionEnd } : null } : null;
  app.update();
  if (had && document.activeElement?.dataset.same !== had.same) {
    // The row has moved up from the closed part, or the button Turn On has done its work.
    const key = had.same.slice(had.same.indexOf(" ") + 1);
    const now = nodeOf(el, had.same) ?? nodeOf(el, `usb2 ${key}`) ?? nodeOf(el, `usb3 ${key}`);
    if (now && had.typed) {
      now.value = had.typed.value;
      now.focus({ preventScroll: true });
      now.setSelectionRange(had.typed.start, had.typed.end);
    } else now?.focus({ preventScroll: true });
  }
  if (hintAt() && !(hintAt().isConnected && hintAt().matches("[aria-disabled]"))) hideHint();

  tellUnsaved(app);
  const { picture } = page.table, before = old.table.picture;
  fill(el, picture.detail === before.detail ? before.used : 0);
  if (litRow(page) && litRow(page) !== litRow(old) && !had?.typed) toLit(el, true);
  if (page.live.title !== old.live.title) app.say(`${page.live.title}. ${page.live.detail}`);
  else if (picture.title !== before.title) app.say(`${picture.title} ${picture.detail}`);
}

/** Sends a name when the person has finished it. */
function rename(app, field) {
  if (!isTyped(field)) return null;
  field.dataset.sent = field.value;
  return change(app, { do: "name", place: placeOf(field), name: field.value });
}
const placeOf = (node) => JSON.parse(node.closest("[data-place]").dataset.place);
const rowAt = (table, node) => {
  const key = keyOf(placeOf(node));
  return table.controllers.flatMap((one) => [...one.rows, ...(one.unused?.rows ?? [])]).find((row) => keyOf(row.place) === key);
};

async function pickPlug(app, anchor) {
  const { table } = app.state.ports, row = rowAt(table, anchor), place = placeOf(anchor);
  const plug = await openMenu(anchor, table.plugs, { label: `Plug of ${row.name}`, chosen: row.plug });
  if (plug && plug !== row.plug) return change(app, { do: "plug", place, plug });
  return show(null);
}

async function pickSelect(app, anchor) {
  const { table } = app.state.ports, what = await openMenu(anchor, table.select, { label: "Select", end: true });
  show(null);
  const { ask } = table.select.find((one) => one.id === what) ?? {};
  if (what && (!ask || await askSheet(app, ask))) return change(app, { do: what });
  return null;
}

function press(app, target) {
  const { table } = app.state.ports, on = (what) => target.closest(`[data-${what}]`);
  let hit;
  if (on("select")) return pickSelect(app, on("select"));
  if ((hit = on("unused"))) {
    const at = Number(hit.dataset.unused);
    const opens = !unfolded.delete(at);
    if (opens) unfolded.add(at);
    app.update();
    // It is at the end, so what comes in would be below the edge.
    if (opens) hit.closest(".row").scrollIntoView({ block: "start", behavior: still.matches ? "auto" : "smooth" });
    return null;
  }
  if ((hit = on("plug"))) return pickPlug(app, hit);
  if ((hit = on("offer"))) return change(app, { do: "socket", place: placeOf(hit), on: true });
  if (!(hit = on("half"))) return null;
  const what = hit.dataset.half, { on: isOn, locked } = rowAt(table, hit)[what];
  if (locked) {
    showHint(hit, locked.title, locked.detail);
    return app.say(`${locked.title}. ${locked.detail}`);
  }
  return change(app, { do: what === "usb2" ? "socket" : "fast", place: placeOf(hit), on: !isOn });
}

/** The table is opened anew, so its closed parts are closed. */
export const startTable = () => { unfolded = new Set(); };

export function mountTable(el, app) {
  const run = (work) => Promise.resolve(work).catch(app.fail);
  newest = null;
  draw = (page) => drawPage(el, app, page);
  el.addEventListener("click", (e) => run(press(app, e.target)));
  el.addEventListener("change", (e) => { if (e.target.matches("[data-name]")) run(rename(app, e.target)); });
  el.addEventListener("input", () => tellUnsaved(app));
  // The first click takes the whole name, as when a file gets another one. The second click goes to a letter.
  el.addEventListener("mousedown", (e) => {
    if (e.button || !e.target.matches("[data-name]") || e.target === document.activeElement) return;
    e.preventDefault();
    e.target.focus();
    e.target.select();
  });
  el.addEventListener("keydown", (e) => {
    if (e.target.matches("[aria-haspopup]") && ["ArrowDown", "ArrowUp"].includes(e.key)) {
      e.preventDefault();
      return run(press(app, e.target));
    }
    if (!e.target.matches("[data-name]") || e.isComposing) return null;
    if (e.key === "Enter") {
      e.preventDefault();
      run(rename(app, e.target));
      e.target.select();
    }
    if (e.key === "Escape") {
      e.target.value = e.target.getAttribute("value");
      e.target.select();
      tellUnsaved(app);
    }
    return null;
  });
  tellUnsaved(app);
  fill(el, 0);
  toLit(el, false);
  return () => {
    draw = null;
    hideHint();
  };
}

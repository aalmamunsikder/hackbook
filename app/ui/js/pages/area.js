// The other pages of "Your Hackintosh": Updates, Startup, Repairs and Backups. All words about this PC come from
// desk/src/installed/. The startup files are open in the same desk as in the editor, so `state.editor` is their frame.
import * as core from "../core.js";
import { badge, button, caution, dot, esc, heading, icon, kindOf, lines, mark, note, single, tower, usbStick, words } from "../parts.js";
import { connectAgent } from "../sheets.js";
import { begin, review, updateDrivers, updateOpenCore } from "./editor.js";

const { home } = core;
const split = (left, right) => `<div class="split"><div class="stage">${left}</div><div class="side">${right}</div></div>`;
const caption = (title, text) => `<div class="caption"><b>${esc(title)}</b>${esc(text)}</div>`;
const page = (more) => ({ step: -1, tools: [], subtitle: ({ state }) => state.home?.macos ?? "macOS", ...more });
const OK = [{ label: "OK", kind: "primary", value: null }];
const PASSWORD = `<p class="kept">${icon("lock", 15, 2)}macOS may ask for your password. Hackbook never sees it.</p>`;
const things = (list) => `<div class="group what">${list.map(([glyph, title, text]) => `<div class="row"><span class="tile">${icon(glyph, 18)}</span>${words(title, text)}</div>`).join("")}</div>`;
const told = (state) => `<span class="answer ${state[1]}">${esc(state[0])}${state[1] === "soft" ? "" : dot(state[1])}</span>`;

const TIME = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
const DAY = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "long" });
/** "Today, 14:20" from seconds since 1970. */
export function when(at) {
  const date = new Date(at * 1000), today = new Date();
  return `${date.toDateString() === today.toDateString() ? "Today" : DAY.format(date)}, ${TIME.format(date)}`;
}

// ---------------------------------------------------------------- the startup files
/** Opens them if they are not open yet. Without `ask` only if macOS needs no password for it. */
export async function openFiles(app, ask) {
  if (app.state.editor) return true;
  if (!ask && !await home.canOpen()) return false;
  app.state.editor = begin(await app.hold(home.openFiles(), "Opening the startup files..."));
  return true;
}
/** They were closed or changed behind the editor. The next page opens them again. */
const forget = (app) => Object.assign(app.state, { editor: null, updated: null });

/** Changes that wait in Startup or in the editor would be lost. True if there are none, or the person wants that. */
async function settled(app) {
  const { editor } = app.state;
  if (!editor?.frame.changes) return true;
  const answer = await app.sheet({
    title: "Save your changes first?",
    body: "There are changes in the startup files that are not saved yet. If you go on without saving, they are lost.",
    buttons: [{ label: "Cancel", value: null }, { label: "Don't Save", kind: "danger", value: "drop" }, { label: "Review and Save...", kind: "primary", value: "save" }],
    cancel: null,
  });
  if (answer === "save") await review(app);
  if (answer !== "drop") return false;
  await core.editor.close();
  forget(app);
  app.guard(false);
  return true;
}

const ASK = "They are in a protected place, so macOS asks for your password. Hackbook copies them once, so that you can always go back, and changes nothing.";
export const mayLook = () => `<div class="group mend look"><span class="tile big">${icon("lock", 20)}</span><div><b>May Hackbook look at the startup files?</b><p>${ASK}</p></div>${button("Look and Copy...", "primary", "data-open-files")}</div>`;

/** The view of a page that needs the files, until they are open. */
const closed = (title, text, picture) => split(picture, `${heading(title, text)}${mayLook()}`);

/** Loads what a page shows, and draws the page again if it is still open. */
async function load(app, id, work) {
  const now = await work();
  app.state.area[id] = now;
  // Only for the drawing that comes at once. A later visit looks again.
  if (app.onPage(id)) {
    app.state.area.fresh = id;
    app.redraw();
  }
  return now;
}
/** For Startup and Backups: opens the files if that needs no password, and loads the page. */
async function begins(app, id, work) {
  if (await openFiles(app, false)) await load(app, id, work);
}
function onLook(el, app, id, work) {
  el.querySelector("[data-open-files]")?.addEventListener("click", () => ask().catch(app.fail));
  const ask = single(async () => {
    if (await openFiles(app, true)) await load(app, id, work);
  });
}

// ---------------------------------------------------------------- updates
const UPDATE = { openCore: "Update...", drivers: "Update...", ready: "Get Ready..." };
let asking = null;                      // the question to Apple that is on the way

/** Asks Apple without holding the window, because it can take a minute. */
function askApple(app) {
  if (asking) return;
  const mine = asking = home.updates();
  mine.then((found) => { app.state.area.updates = found; }, app.fail).finally(() => {
    asking = null;
    if (app.onPage("updates")) app.redraw();
  });
}

function update(item, i, group) {
  const picture = item.release ? badge(item.release) : `<span class="tile big">${icon(item.icon, 20)}</span>`;
  const look = item.act && item.state && item.act !== "more";
  const end = item.act === "more" ? `${told(item.state)}${icon("next", 13, 2.2)}` : `${item.state ? told(item.state) : ""}${item.act ? button(look ? "Look..." : UPDATE[item.act], look || i ? "" : "primary", `data-update="${group} ${i}" aria-label="${esc(item.title)}: ${look ? "look" : UPDATE[item.act]}"`) : ""}`;
  const inside = `${picture}${words(item.title, item.text)}${end}`;
  return item.act === "more" ? `<button class="row" data-update="${group} ${i}">${inside}</button>` : `<div class="row">${inside}</div>`;
}

export const updates = page({
  id: "updates",
  area: "updates",
  cls: "updates",
  title: "Updates",
  status: () => (asking ? "Hackbook asks Apple now. That can take a minute." : "macOS installs its own updates. Hackbook never starts one."),
  buttons: (app) => [{ label: "Look Again", disabled: !!asking, act: () => { app.state.area.updates = null; askApple(app); app.redraw(); } }],
  view({ state: { area } }) {
    const found = area.updates;
    if (!found) return `${heading("Looking for updates", "Hackbook compares every update with the parts and the drivers of this PC.")}<div class="group wait"><span class="spin"></span><p>Asking Apple and looking at your drivers</p></div>`;
    return `${heading(found.title, found.text)}
      <h3>For this PC</h3><div class="group renew">${found.ready.map((item, i) => update(item, i, "ready")).join("")}</div>
      <h3>Newer versions of macOS</h3><div class="group renew">${found.newer.map((item, i) => update(item, i, "newer")).join("")}</div>`;
  },
  mount(el, app) {
    if (!app.state.area.updates) askApple(app);
    const go = single(async (which) => {
      const [group, i] = which.split(" "), item = app.state.area.updates[group][i];
      if (item.act === "more") return app.sheet({ title: item.title, body: item.more.join("\n\n"), wide: true, buttons: OK });
      if (item.act === "ready") return getReady(app);
      return renew(app);
    });
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-update]");
      if (b) go(b.dataset.update).catch(app.fail);
    });
  },
});

/** OpenCore with its drivers, or only the drivers. The files say which. */
async function renew(app) {
  if (!await openFiles(app, true)) return;
  const { frame } = app.state.editor;
  if (!frame.newer && !frame.updates) {
    app.state.area.updates = null;
    askApple(app);
    app.redraw();
    return app.sheet({ title: "Your startup files are up to date", body: "OpenCore and its drivers are the newest ones that Hackbook knows.", buttons: OK });
  }
  // After Cancel, Stop or a mistake the list still fits, so its buttons have to work.
  const missing = ({ editor }) => JSON.stringify([editor?.frame.newer, editor?.frame.updates]), before = missing(app.state);
  try {
    await (frame.newer ? updateOpenCore(app) : updateDrivers(app));
  } finally {
    if (!app.state.area.updates || missing(app.state) !== before) {
      app.state.area.updates = null;
      if (app.onPage("updates")) app.redraw();
    }
  }
}

async function getReady(app) {
  const list = await app.hold(home.ready());
  const row = ({ title, text, done, at }, i) => {
    const more = `${text}${at ? ` ${when(at).replace("Today", "today")}.` : ""}`;
    return done === null ? `<label class="row"><input type="checkbox" class="tick" data-tick="${i}" aria-label="${esc(title)}">${words(title, more)}</label>`
      : `<div class="row">${dot(done ? "good" : "care", true)}${words(title, more)}</div>`;
  };
  const late = list.some((one) => one.done === false);
  const yes = await app.sheet({
    wide: true,
    title: "Before you update macOS",
    body: "If an update ever goes wrong, these bring your PC back.",
    html: `<div class="group ready">${list.map(row).join("")}</div><p class="kept">${late ? "Hackbook advises to do the orange ones first." : "Then look for the update in System Settings."}</p>`,
    buttons: [{ label: "Not Now", value: false }, { label: "Open System Settings", kind: "primary", value: true, disabled: true }],
    cancel: false,
    mount(el, close, api) {
      const ticks = [...el.querySelectorAll("[data-tick]")];
      ticks.forEach((tick) => tick.addEventListener("change", () => api.enable(true, ticks.every((one) => one.checked))));
    },
  });
  if (yes) await home.settings("updates");
}

// ---------------------------------------------------------------- startup
const WAITS = [[null, "Don't show the menu"], [0, "Until I choose"], [3, "3 seconds"], [5, "5 seconds"], [10, "10 seconds"], [15, "15 seconds"], [20, "20 seconds"], [30, "30 seconds"], [60, "One minute"]];
const popup = (name, list, now) => `<span class="popup"><select data-choose="${name}" aria-label="${esc(name)}">${list.map(([value, label]) => `<option value="${esc(String(value))}" ${value === now ? "selected" : ""}>${esc(label)}</option>`).join("")}</select></span>`;
const toggle = (name, on, label) => `<button class="switch" role="switch" aria-checked="${on}" aria-label="${esc(label)}" data-toggle="${name}"><i></i></button>`;

/** No look of the start menu can have this name. */
const WORDS = "/";
/** Hackbook's own look, in small letters. The numbers are the same pictures as in the real menu. */
const OWN = "hackbook";

/** What the person sees when the PC starts, small. */
function menu({ wait, look }, release) {
  const line = wait === null ? "macOS starts at once" : wait === 0 ? "It waits until you choose" : `Starts in ${wait} seconds`;
  const drive = (name, on, inside) => `<li class="${on ? "on" : ""}">${inside}<span>${name}</span></li>`;
  if (wait === null) return `<div class="menu off"><p>${line}</p></div>`;
  if (look === null) return `<div class="menu text"><pre>OpenCore Boot Menu\n\n  1. macOS *\n  2. Another system\n\nChoose an entry: _</pre></div>`;
  if (look.toLowerCase() === OWN) {
    const number = (name) => `<img src="art/menu/${name}.webp" alt="">`;
    return `<div class="menu own"><ul>${drive("macOS", true, number(release ?? "macos"))}${drive("Other", false, number("drive"))}</ul><p>${line}</p></div>`;
  }
  return `<div class="menu"><ul>${drive("macOS", true, release ? badge(release) : `<i>${icon("layers", 24)}</i>`)}${drive("Other", false, `<i>${icon("drive", 24)}</i>`)}</ul><p>${line}</p></div>`;
}

const waits = (now) => (WAITS.some(([value]) => value === now) ? WAITS : [...WAITS, [now, `${now} seconds`]]);
export const startup = page({
  id: "startup",
  area: "startup",
  cls: "works startup",
  title: "Startup",
  status: ({ state: { area: { startup: now } } }) => (!now ? "Hackbook changes nothing without asking you." : now.readOnly ? "These files can't be changed safely. The editor says why." : now.changes ? `${now.changes === 1 ? "One change is" : `${now.changes} changes are`} not saved yet.` : "Nothing is changed until you save."),
  buttons: (app) => (app.state.area.startup && app.state.editor ? [
    { label: "More in the Editor...", act: () => app.go("editor") },
    { label: "Review and Save...", kind: "primary", disabled: !app.state.area.startup.changes, act: () => save(app) },
  ] : []),
  view({ state }) {
    const now = state.editor && state.area.startup, start = state.home?.rows.find((row) => row.id === "start");
    if (!now) return closed("How this PC starts", "The start menu comes before macOS. You choose there what to start.", tower(0.62, true, kindOf(state.home)));
    const off = now.readOnly, row = (title, text, end) => `<div class="row">${words(title, text)}${end}</div>`;
    const looks = [...now.looks.map(({ id, name }) => [id, name]), [WORDS, "Only words"]], look = now.look ?? WORDS;
    return split(`<h3>Your start menu</h3>${menu(now, state.home?.release)}${caption(looks.find(([id]) => id === look)[1], "The look of the start menu")}`,
      `${heading("How this PC starts", "The start menu comes before macOS. You choose there what to start.")}
      <fieldset ${off ? "disabled" : ""}><div class="group starts">
        ${row("Start first", "What starts if you press nothing.", button("How...", "", "data-first"))}
        ${row("Wait", "The time to choose something else.", popup("wait", waits(now.wait), now.wait))}
        ${row("Look", "The start menu with pictures, or a plain list.", popup("look", looks, look))}
        ${row("Show text while starting", "Only to find a mistake. Usually it is off.", toggle("text", now.text, "Show text while starting"))}
        ${row("Keep a start log", "If macOS stops one day, Hackbook reads there why.", toggle("logs", now.logs, "Keep a start log"))}
      </div></fieldset>
      ${start ? `<div class="group starts">${row(start.title, start.detail, start.state === "good" ? told(["Yes", "good"]) : start.act ? button("How...", "", "data-stick") : "")}</div>` : ""}`);
  },
  mount(el, app) {
    if (!app.state.editor || !app.state.area.startup) {
      onLook(el, app, "startup", home.startup);
      begins(app, "startup", home.startup).catch(app.fail);
      return;
    }
    // The editor can have changed the same settings.
    home.startup().then((now) => { if (app.onPage("startup") && JSON.stringify(now) !== JSON.stringify(app.state.area.startup)) take(app, now); }).catch(console.error);
    const set = single(async (what, words) => {
      try {
        take(app, await app.hold(home.setStartup(what), words));
      } catch (error) {
        app.redraw();                   // the switch shows what is really there
        throw error;
      }
    });
    el.addEventListener("change", (e) => {
      const name = e.target.dataset.choose, { value } = e.target;
      if (name === "wait") set({ wait: value === "null" ? null : Number(value) }, "").catch(app.fail);
      if (name === "look") set({ look: value === WORDS ? null : value }, value === WORDS ? "" : "Changing the look...").catch(app.fail);
    });
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-toggle], [data-first], [data-stick]");
      if (!b) return;
      if ("first" in b.dataset) return first(app);
      if ("stick" in b.dataset) return withoutStick(app);
      const name = b.dataset.toggle;
      set({ [name]: b.getAttribute("aria-checked") !== "true" }, name === "logs" ? "Getting the files of OpenCore..." : "").catch(app.fail);
    });
  },
});
function take(app, now) {
  app.state.area.startup = now;
  if (app.state.editor) app.state.editor.frame.changes = now.changes;
  app.guard(now.changes > 0);
  if (app.onPage("startup")) app.redraw();
}
async function save(app) {
  await review(app);
  if (app.state.editor) await load(app, "startup", home.startup);
}
const first = (app) => app.sheet({
  title: "Choose it in the start menu",
  body: "OpenCore remembers what starts first. You tell it once, in the start menu itself.",
  html: lines([
    { title: "Restart this PC", detail: "The start menu comes up. If it doesn't, choose a time under Wait first." },
    { title: "Go to the system that you want", detail: "Use the arrow keys." },
    { title: "Hold Control and press Return", detail: "From now on this one starts if you press nothing." },
  ], 1),
  buttons: OK,
});
export const withoutStick = (app) => app.sheet({
  title: "Start without the stick",
  body: "The startup files have to be on the drive with macOS. A program on your USB stick copies them there.",
  html: lines([
    { title: "Open the USB stick in the Finder", detail: "It is on the left side of the window." },
    { title: "Double-click Start without the stick", detail: "It copies the files and checks them. macOS asks for your password." },
    { title: "Is Windows or Linux on the same drive?", detail: "Then open Hackbook there once. Under After Installing, it adds macOS to the start list of this PC." },
    { title: "Take the stick out and restart", detail: "Keep it in a safe place. It is your way back." },
  ], 1),
  buttons: OK,
});

// ---------------------------------------------------------------- repairs
const box = ({ id, icon: glyph, title, detail, found }) => `<button class="group tile-card ${found ? "found" : ""}" data-problem="${id}"><span class="tile big">${icon(glyph, 20)}</span>${words(title, detail, found ? "care" : "")}${found ? '<i class="needs" role="img" aria-label="Hackbook has seen something"></i>' : ""}${icon("next", 13, 2.2)}</button>`;
export const repairs = page({
  id: "repairs",
  area: "repairs",
  cls: "repairs",
  title: "Repairs",
  status: "Hackbook looks for the reason first. It changes nothing without asking you.",
  buttons: (app) => [{ label: "Connect an AI Agent...", act: () => connectAgent(app) }, { label: "Open the Editor...", act: async () => { if (await openFiles(app, true)) app.go("editor"); } }],
  view: ({ state: { area } }) => `${heading("What is wrong?", "Choose what you notice. Hackbook looks for the reason and offers one repair at a time.")}
    <div class="problems">${(area.tiles ?? []).map(box).join("")}</div>
    <div class="group"><div class="row nostart"><span class="accent">${icon("halted", 22, 1.8)}</span>${words("macOS does not start at all", "Start from the USB stick, or open Hackbook in Windows or Linux. It reads there why macOS stopped.")}${button("Show Me...", "", "data-dead")}</div></div>`,
  mount(el, app) {
    if (!app.state.area.tiles) load(app, "repairs", async () => { app.state.area.tiles = await home.tiles(); }).catch(app.fail);
    const go = single((id) => openRepair(app, id));
    el.addEventListener("click", (e) => {
      if (e.target.closest("[data-dead]")) return noStart(app);
      const b = e.target.closest("[data-problem]");
      if (b) go(b.dataset.problem).catch(app.fail);
    });
  },
});
const noStart = (app) => app.sheet({
  title: "If macOS does not start",
  body: "Your own files are still there. One of these ways brings you back.",
  html: lines([
    { title: "Start from your USB stick", detail: "It still has files that work. Tap F8, F11 or F12 when the PC turns on, and choose the stick." },
    { title: "Then go back in Backups", detail: "Hackbook has a copy from before every change." },
    { title: "Or ask Hackbook why", detail: "Open it in Windows or Linux with the stick plugged in. It reads the start log and offers a repair." },
  ], 1),
  buttons: OK,
});

/** Looks for the reason, and shows the page about it. */
export async function openRepair(app, id) {
  app.state.area.repair = await app.hold(home.repair(id), "Looking for the reason...");
  if (app.onPage("repair")) return app.redraw(true);
  app.go("repair");
}

const NIGHT = (view) => `<h3>${esc(view.night_title)}</h3><ol class="night">${view.night.map((m) => `<li class="${m.alone ? "care" : m.icon === "moon" ? "" : "good"}"><time>${esc(m.at)}</time><span>${icon(m.icon, 14, 2.4)}</span><div><b>${esc(m.title)}</b>${m.detail ? `<small>${esc(m.detail)}</small>` : ""}</div></li>`).join("")}</ol><p class="slept">${esc(view.slept)}</p>`;
const PART = { picture: ["gpu"], internet: ["wifi"], sound: ["sound"], windows: ["drive"] };
/** Only a change that Hackbook advises has a blue button. */
const kindOfCard = ({ act }) => (act.do === "undo" || act.again ? "" : "primary");
const warns = (text) => (text ? `<p class="warns">${caution(18)}${esc(text)}</p>` : "");
const cardOf = (c, i, one) => (one ? `<div class="group mend">${c.act.do === "undo" ? dot("good", true) : `<span class="tile big">${icon(c.icon, 20)}</span>`}<div><b>${esc(c.title)}</b><p>${esc(c.text)}</p>${warns(c.act.warning)}</div>${button(c.button, kindOfCard(c), `data-card="${i}"`)}</div>`
  : `<div class="row"><span class="tile">${icon(c.icon, 18)}</span>${words(c.title, c.text)}${button(c.button, i ? "" : kindOfCard(c), `data-card="${i}"`)}</div>`);
const cards = (all) => (all.length > 1 ? `<div class="group options">${all.map((c, i) => cardOf(c, i)).join("")}</div>` : all.map((c, i) => cardOf(c, i, true)).join(""));

export const repair = page({
  id: "repair",
  area: "repairs",
  cls: "came",
  title: "Repairs",
  subtitle: ({ state }) => state.area.repair.name,
  status: ({ state: { area: { repair: view } } }) => view.status ?? (view.id === "sleep" ? "macOS writes this down by itself. Hackbook only reads it." : "Try one thing at a time."),
  buttons(app) {
    const { asks, waits, said_no: no, no_wake: canSay, no_yes: never } = app.state.area.repair;
    return [{ label: "Back", act: () => app.backward() },
      ...(no ? [{ label: "It Works Now", act: () => solved(app, true) }] : []),
      ...(canSay ? [{ label: "It Does Not Wake Up", act: () => noWake(app) }] : []),
      ...(waits ? [{ label: "Done", kind: "primary", act: () => app.go("repairs") }] : []),
      ...(asks ? [{ label: "It Did Not Help", act: () => solved(app, false) }, { label: "It Works Now", kind: "primary", disabled: never, act: () => solved(app, true) }] : [])];
  },
  view({ state }) {
    const view = state.area.repair;
    const left = view.night.length ? NIGHT(view) : (view.id === "usb" ? usbStick("graphite") : PART[view.id] ? tower(0.62, true, kindOf(state.home)) : state.home?.release ? badge(state.home.release, state.home.name) : tower(0.62, true, kindOf(state.home))) + caption(view.name, state.home?.macos ?? "macOS");
    return split(left, `${heading(view.title, view.text)}${cards(view.cards)}${view.steps_title ? `<h3>${esc(view.steps_title)}</h3>` : ""}${view.steps.length ? lines(view.steps, 1) : ""}${view.notes.map((n) => note(n.icon, n.title, n.text)).join("")}`);
  },
  mount(el, app) {
    const { repair: view } = app.state.area;
    if (PART[view.id]) mark(el, PART[view.id], "care");
    const act = single((card) => ACTS[card.act.do](app, card));
    el.addEventListener("click", (e) => {
      const at = e.target.closest("[data-card]")?.dataset.card;
      if (at) act(view.cards[at]).catch(app.fail);
    });
  },
});

const ACTS = {
  settings: (app, { act }) => home.settings(act.page),
  patcher: () => home.patcher(),
  drive: (app) => putOnDrive(app),
  async hibernation(app, { title, act: { settings, warning } }) {
    if (!await app.sheet({
      title: `${title}?`,
      body: "The settings from before are kept, and Undo brings them back. Your files and the startup files stay as they are.",
      html: `<div class="group asked">${settings.map((one) => `<div class="row"><b>${esc(one.title)}</b><span>On → Off</span></div>`).join("")}</div><small class="named">In macOS: ${esc(settings.map((one) => one.name).join(", "))}</small>${warns(warning)}${ASKS}`,
      buttons: [{ label: "Cancel", value: false }, { label: "Change Settings", kind: "primary", value: true }],
      cancel: false,
    })) return;
    await sleepSettings(app, "turnOff");
  },
  async undo(app) {
    if (!await app.sheet({
      title: "Bring back the settings from before?",
      body: "macOS can then hibernate again during a long sleep. Your files and the startup files stay as they are.",
      html: ASKS,
      buttons: [{ label: "Cancel", value: false }, { label: "Undo", kind: "primary", value: true }],
      cancel: false,
    })) return;
    await sleepSettings(app, "undo");
  },
  async change(app, { title, text, button: label, act: { change } }) {
    if (!await settled(app)) return;
    const { id, goes } = app.state.area.repair, stick = goes ? goes.stick : label.includes("Stick");
    if (!await app.sheet({
      title: `${title}?`,
      body: text,
      html: things([
        [stick ? "usb" : "drive", `It goes on ${goes?.name ?? (stick ? "the USB stick" : "the drive with macOS")}`, goes?.back ?? "Have a second way to start this PC ready."],
        ["check", "Only this is changed", "The files from before are kept. You find them in Backups."],
      ]) + (stick ? "" : PASSWORD),
      buttons: [{ label: "Cancel", value: false }, { label: stick ? "Put on the Stick" : "Change the Files", kind: "primary", value: true }],
      cancel: false,
    })) return;
    try {
      await app.hold(home.change(id, change), "Changing the startup files...");
    } finally {
      // Also if nothing was changed: a stick can have come or gone, and then the page has to say another place.
      forget(app);
      await openRepair(app, id);
    }
  },
};

const ASKS = `<p class="warns asks">${icon("lock", 18, 1.8)}macOS asks for your password. Hackbook never sees it.</p>`;
/** Changes settings of macOS itself, or takes that back. The startup files have nothing to do with it. */
async function sleepSettings(app, answer) {
  await app.hold(home.hibernation(answer), answer === "turnOff" ? "Changing the sleep settings..." : "Bringing back the settings from before...");
  await refresh(app);
  // After a no the page says what to try next.
  await (answer === "didNotHelp" ? noWake(app) : openRepair(app, "sleep"));
}
/** The person says that the PC does not wake up. macOS can't tell that by itself. */
async function noWake(app) {
  app.state.area.repair = await app.hold(home.noWake(), "Looking for the reason...");
  app.redraw(true);
}

async function putOnDrive(app) {
  if (!await settled(app)) return false;
  const { id } = app.state.area.repair;
  if (!await app.sheet({
    title: "Make the same change on the drive?",
    body: "macOS has it without the stick from then on. The files from before are kept, and you find them in Backups.",
    html: PASSWORD,
    buttons: [{ label: "Cancel", value: false }, { label: "Change the Drive", kind: "primary", value: true }],
    cancel: false,
  })) return false;
  if (!await app.hold(home.changeDrive(id), "Changing the startup files...")) {
    await finished(app, id, "Good, it works", "The drive has no startup files yet, so nothing was changed there. When you open Start without the stick on the stick, it takes this change along.");
    return true;
  }
  await finished(app, id, "The drive has the change too", `Take the stick out and restart.${id === "windows" ? " Tap F8, F11 or F12 when the PC turns on, and choose the drive with macOS once." : ""} Keep the stick in a safe place.`);
  return true;
}
async function solved(app, works) {
  const { id, drive, name, settings } = app.state.area.repair;
  if (settings && !works) return sleepSettings(app, "didNotHelp");
  if (works && drive) return putOnDrive(app);
  if (works) return finished(app, id, "Good", `Hackbook remembers that ${name === "Sleep" ? "it sleeps well" : "this works"} now.`);
  if (!await settled(app)) return;
  try {
    await app.hold(home.solved(id, false), id === "sound" ? "" : "Taking the change back...");
  } finally {
    // Also if the change could not be taken back: the question is answered then, and the page begins anew.
    forget(app);
    await refresh(app);
    await openRepair(app, id);
  }
}
async function finished(app, id, title, body) {
  await app.hold(app.state.area.repair.settings ? home.hibernation("helped") : home.solved(id, true));
  // Changes that wait in Startup stay. After a change of the drive there are none, and the files are closed.
  if (!app.state.editor?.frame.changes) forget(app);
  await refresh(app);
  app.go("repairs");
  await app.sheet({ title, body, buttons: OK });
}
/** The answers of the person count on the other pages too. */
async function refresh(app) {
  app.state.area.tiles = null;
  app.state.home = await app.hold(home.look(), "Looking at your hackintosh...");
}

// ---------------------------------------------------------------- backups
function copy(one) {
  const now = !one.id, text = [one.at ? when(one.at) : "Since the beginning", one.started !== false ? "" : now ? "Restart to try them" : "Not started with yet"].filter(Boolean).join(". ");
  return `<div class="row">${one.started ? dot("good", true) : `<span class="dot quiet big">${icon("minus", 12, 3)}</span>`}${words(one.title, `${text}.`)}${now ? "" : button("Go Back...", "", `data-back="${esc(one.id)}" aria-label="Go back to: ${esc(one.title)}"`)}</div>`;
}
export const backups = page({
  id: "backups",
  area: "backups",
  cls: "works backups",
  title: "Backups",
  subtitle: ({ state }) => (state.area.backups && state.editor ? `Startup files on ${state.area.backups.drive}` : "Startup files of this PC"),
  status: "The copies hold your serial numbers, so don't share them.",
  buttons(app) {
    const now = app.state.editor && app.state.area.backups;
    if (!now) return [];
    return [{ label: "Save a Copy Elsewhere...", act: () => elsewhere(app) },
      // Only after a start from the stick, because nobody knows before that if its files work.
      ...(now.stick?.started && !now.stick.same && !now.on_stick ? [{ label: "Copy to the Drive...", kind: "primary", act: () => updateDrive(app) }] : []),
      ...(now.on_stick ? [] : [{ label: "Update the Stick...", kind: now.stick?.started ? "" : "primary", disabled: !now.stick || now.stick.same, act: () => updateStick(app) }])];
  },
  view({ state }) {
    const now = state.editor && state.area.backups;
    if (!now) return closed("You can always go back", "Hackbook copies the startup files before every change, and remembers which ones started macOS.", usbStick("silver"));
    const { stick } = now;
    const under = now.on_stick ? caption(now.drive, "macOS starts from this stick") : now.several ? caption("Two sticks are plugged in", "Take one out, and look here again") : !stick ? caption("Rescue stick", "Plug it in to see if it is up to date")
      : `<div class="caption">${dot(stick.same ? "good" : "care", true)}<b>${esc(stick.name)}</b>${stick.same ? "Its files fit the ones on the drive" : "Its files are not the same as those on the drive"}</div>`;
    return split(`<h3>${now.on_stick ? "Your stick" : "Rescue stick"}</h3><div class="${stick || now.on_stick ? "" : "away"}">${usbStick("silver")}</div>${under}`,
      `${heading("You can always go back", "Hackbook copies the startup files before every change, and remembers which ones started macOS.")}<div class="group copies">${now.list.map(copy).join("")}</div>`);
  },
  mount(el, app) {
    if (!app.state.editor || !app.state.area.backups) onLook(el, app, "backups", home.backups);
    // A stick can have come or gone since the last visit.
    if (app.state.area.fresh === "backups") app.state.area.fresh = null;
    else begins(app, "backups", home.backups).catch(app.fail);
    const go = single((id) => goBack(app, id));
    el.addEventListener("click", (e) => {
      const id = e.target.closest("[data-back]")?.dataset.back;
      if (id) go(id).catch(app.fail);
    });
  },
});

async function goBack(app, id) {
  const { list } = app.state.area.backups, one = list.find((copy) => copy.id === id);
  if (!await settled(app)) return;
  if (!await app.sheet({
    title: `Go back to the files from ${when(one.at).replace("Today", "today")}?`,
    body: "macOS and your own files stay as they are. Only the startup files change.",
    html: things([
      ["undo", "OpenCore, its drivers and the settings change back", "All of them together, because they belong together."],
      ["clock", "The files of today are kept as well", "So you can undo this too."],
    ]),
    buttons: [{ label: "Cancel", value: false }, { label: "Go Back", kind: "primary", value: true }],
    cancel: false,
  })) return;
  if (!await openFiles(app, true)) return;
  const { frame } = await app.hold(core.editor.restore(id), "Going back...");
  app.state.editor = begin(frame);
  Object.assign(app.state.area, { startup: null, updates: null });
  await load(app, "backups", home.backups);
  await app.sheet({ title: "The files are back", body: app.state.area.backups.on_stick ? "Restart to start macOS with them." : "Restart to start macOS with them. If it does not start, start from your USB stick. If all is well, choose Update the Stick here, so that both have the same.", buttons: OK });
}

async function elsewhere(app) {
  if (!await app.sheet({
    title: "Save a copy of the startup files?",
    body: "Choose a folder outside this PC, such as a USB stick or a cloud. Hackbook puts a folder with the name EFI in it. It holds your serial numbers, so don't give it to anybody.",
    buttons: [{ label: "Cancel", value: false }, { label: "Choose a Folder...", kind: "primary", value: true }],
    cancel: false,
  })) return;
  const name = await app.hold(home.exportFiles(), "Saving the copy...");
  if (name) await app.sheet({ title: "The copy is saved", body: `It is in ${name}, in the folder EFI.`, buttons: OK });
}

/** For files that macOS has started with from the stick, such as new ones with every USB socket in them. */
async function updateDrive(app) {
  const { stick, drive } = app.state.area.backups;
  if (!await settled(app)) return;
  if (!await app.sheet({
    title: `Put the files of ${stick.name} on ${drive}?`,
    body: "macOS was started from the stick this time. With the same files on the drive, it starts like that without the stick too. Do this only if everything works well now.",
    html: things([["drive", "OpenCore, its drivers and the settings change", "All of them together. Windows, Linux and your own files stay."], ["clock", "macOS starts by itself after 20 seconds", "The start menu of the stick waits until you choose. A time that you have chosen yourself stays."], ["check", "The files from before are kept", "You find them in Backups."]]) + PASSWORD,
    buttons: [{ label: "Cancel", value: false }, { label: "Copy to the Drive", kind: "primary", value: true }],
    cancel: false,
  })) return;
  await app.hold(home.updateDrive(), "Writing to the drive...");
  forget(app);
  Object.assign(app.state.area, { startup: null, updates: null, tiles: null });
  if (await openFiles(app, true)) await load(app, "backups", home.backups);
  await app.sheet({ title: "The drive has the files of the stick now", body: "Take the stick out and restart. Keep the stick in a safe place: it is your way back.", buttons: OK });
}

async function updateStick(app) {
  const { stick, drive, list } = app.state.area.backups;
  if (!await settled(app)) return;
  if (!list[0].started && !await app.sheet({
    title: list[0].started === false ? "Restart first" : "Has macOS started with these files?",
    body: `${list[0].started === false ? `macOS has not started with the files of ${drive} yet.` : `OpenCore does not tell if macOS has started with the files of ${drive}.`} If they don't work, the stick is your way back, so it should keep its own files until you know.`,
    buttons: [{ label: "Update Anyway...", value: true }, { label: "Cancel", kind: "primary", value: false }],
    cancel: false,
  })) return;
  if (!await app.sheet({
    title: `Put the files of ${drive} on ${stick.name}?`,
    body: `${stick.started ? "macOS was started from the stick this time, with other files than those on the drive. The ones on the stick are replaced. " : ""}Do this only if macOS starts well from the drive. The stick is your way back, so it should always have files that work.`,
    html: things([["usb", "Only the startup files on the stick change", "The installer and everything else on it stay."], ["check", "The files from before are kept", "On this PC."]]),
    buttons: [{ label: "Cancel", value: false }, { label: "Update the Stick", kind: "primary", value: true }],
    cancel: false,
  })) return;
  if (!await openFiles(app, true)) return;
  await app.hold(home.updateStick(), "Writing to the stick...");
  await load(app, "backups", home.backups);
}

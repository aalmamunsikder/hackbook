// Starts Hackbook: the window, navigation, sidebar, toolbar, bottom bar and keyboard.
import * as core from "./core.js";
import { esc, icon, button, kindOf, loadArt, single } from "./parts.js";
import { createSheets, openSettings, openHelp, askShape, askStart, needDrive, tellCores, tellDisplay } from "./sheets.js";
import { welcome, check, goOn } from "./pages/start.js";
import { terms, choose, key } from "./pages/choices.js";
import { askOld, askTable, ports } from "./pages/ports.js";
import { settled } from "./pages/table.js";
import { build, macos, write, stopping, stopStick } from "./pages/work.js";
import { askRenew, files, printFiles } from "./pages/files.js";
import { usb, toStick } from "./pages/stick.js";
import { settings, install, after, load, printGuide } from "./pages/guide.js";
import { editor, mayClose, updated } from "./pages/editor.js";
import { finish, fix, graphics, openWorks, patch as graphicsSteps, works } from "./pages/after.js";
import { again, comeBack, findOut, plug, reason, why } from "./pages/return.js";
import { answer, none, shown as question } from "./pages/screen.js";
import { backups, repair, repairs, startup, updates } from "./pages/area.js";
import { AREA, lookAgain, overview } from "./pages/home.js";

const PAGES = { overview, updates, startup, repairs, repair, backups, welcome, check, terms, choose, ports, build, files, macos, usb, write, key, settings, install, after, works, graphics, patch: graphicsSteps, fix, finish, editor, return: comeBack, plug, why, shown: question, none, answer, reason, again, updated };
/** After a start from the installer drive. They need no checked PC, and Back follows the history. */
const BACK = ["return", "plug", "why", "shown", "none", "answer", "reason", "again", "updated"];
const GUIDE = ["settings", "install", "after"];
const STEPS = [["Check", "search"], ["Choose macOS", "layers"], ["Build", "hammer"], ["USB Stick", "usb"], ["Install", "install"], ["After Installing", "done"]];
/** The first page. In macOS there is nothing to set up, so it is the one about the PC. */
let HOME = { id: "welcome", reading: false };
const $ = (id) => document.getElementById(id);
const root = document.documentElement, pageEl = $("page"), { appWindow } = core;
const mac = /mac/i.test(navigator.platform);

// ---------------------------------------------------------------- state
// `built`, `advice`, `written` and `result` are worked out in sync(). `builds` has the finished startup files of each
// version and drive: {choices: {advice, here}}, where `here` means made since the start of the program. `making`: new
// ones are wanted, although some are finished. `last` is what the core found from before. `tries` are the alternatives
// for the next files, and `about` is the open tab of the files page.
// `confirmed` = the version and the drive for which the person has answered every question about erasing. Nothing is
// built for another choice.
// `wanted`: the changes that the next files of one choice must have, while its questions are asked again: {choice, tries}.
// The USB ports: `ports` is their page, or null if there is nothing to check on this PC. Finished files with `old` in
// `builds` have other ports than the person wants, for the reason in it, and `wanted` there = the person uses them anyway.
// macOS from Apple: `apple` is the notice before it, `licence` = the person pressed its button, `gotFor` = the version
// that is here and checked, `macos` = that is the chosen one, and `gotMacos` is what the job said. `whole`: all of macOS
// goes on the stick, so that the installation needs no internet, and `gotWhole` = that is what is here.
// The stick: `page` is the list, `stick` the chosen id, `look` what is on it, `order` what the person confirmed,
// `refused` why Hackbook can't make sticks here. `made`: in the demo what each stick holds, {id: {is, name}}, or
// {id: null} for one that was not finished. For a real PC the finished stick of each version and drive: {choices: {result}}.
// `editor` is the open editor for startup files: see pages/editor.js. It stays when the PC is checked again.
// `runs`: the person has said that macOS runs. It counts for the version and the drive of that moment, and `ran` keeps which.
// `works` and `fix` belong to pages/after.js.
// `from`, `why`, `place`, `fixed`, `reason` and `byHand` belong to pages/return.js, `shown` and `answer` to pages/screen.js. They stay when the PC is checked again.
// `bios` belongs to pages/guide.js and stays when the PC is checked again: `of` = the PC that `open` is about, `open` = how it
// gets into its BIOS, `refused` = it did not let Hackbook restart it, and `restarted` = it was in the BIOS since then.
// The running job: `task` is its place in the list, `canStop`, `stopping`, and `closing` = the window closes after it.
const fresh = () => ({
  checked: false, opened: false, part: 0, noted: false, agreed: false, direct: false, release: null, drive: null,
  builds: {}, last: null, making: false, wanted: null, advice: null, tries: [], about: "next", built: false,
  confirmed: null, ports: null,
  apple: null, licence: false, macos: false, gotFor: null, gotMacos: null, whole: null, gotWhole: false,
  page: null, stick: null, look: null, order: null, refused: null, stickLost: null, made: {}, written: false, result: null,
  key: null, runs: false, works: null, fix: null, reading: false, busy: false, task: 0, canStop: true, stopping: false, closing: false,
});
// `sample` is the made-up PC of the demo, or null for this PC. `pc` is null until the first check.
// `system` says what works on this system: {check, build, note, limit}.
// `area`: what the pages of "Your Hackintosh" show: {updates, startup, tiles, repair, backups}.
const state = { mac: false, home: null, area: {}, system: { check: true, build: true, note: null, limit: null }, sample: null, pc: null, editor: null, from: null, why: null, place: null, fixed: null, reason: null, shown: null, answer: null, updated: null, byHand: false, bios: { of: null, open: null, refused: false, restarted: false }, ...fresh(),
  get runs() { return !!this.ran && this.ran === choices(); },
  set runs(yes) { this.ran = yes ? choices() : null; },
};

/** Checks this PC, or loads the sample of the demo. */
const look = () => (state.sample ? core.sample(state.sample) : core.check().then(complete));

/** Asks for what a scan often can't see. Null when the person cancels. The cores can stay unknown. */
async function complete(pc, opened = false) {
  if (pc?.asks_shape) {
    const shape = await askShape(app, opened);
    pc = shape && await core.tellShape(pc.id, shape);
  }
  return pc?.asks_cores ? tellCores(app, pc, opened) : pc;
}

/** The texts of the core speak about this PC. For a saved report they are about another one. */
function aboutThatPc(it) {
  if (typeof it === "string") return it.replace(/\b([Tt])his PC\b/g, "$1hat PC");
  if (it && typeof it === "object") for (const key of Object.keys(it)) it[key] = aboutThatPc(it[key]);
  return it;
}

/** Puts a PC in place and forgets everything that was decided for the last one. `opened`: it comes from a saved report. */
function take(pc, opened = false) {
  if (opened) aboutThatPc(pc);
  Object.assign(state, fresh(), { pc, opened, checked: opened, part: pc?.focus ?? 0 });
  if (opened) state.bios.restarted = false;     // what this PC says now has nothing to do with the other one
}
const choices = ({ release, drive } = state) => `${release} ${drive}`;
/** Every question about the chosen drive was answered. */
const sure = () => state.confirmed === choices();
const usable = () => state.checked && state.pc?.verdict !== "blocked";

// ---------------------------------------------------------------- navigation
let page = welcome, here = HOME, past = [], ahead = [];
let cleanup = null, turn = 0, shown = 0, shownAt = 0, saying = 0;
const val = (v) => (typeof v === "function" ? v(app) : v);
const tools = () => val(page.tools) ?? [];
/** A check or a job is running, or the editor is open, so the way out is the page's own button. */
const locked = () => state.busy || page === editor || !!wait?.words || (page === check && !state.checked);
/** Something that takes a moment. The page and the bars take no clicks until then, because what the person changes
 * meanwhile would not count. `words` say what is going on, if it can take longer. */
let wait = null;
async function hold(work, words = "") {
  const mine = wait = { words }, inside = pageEl.contains(document.activeElement);
  pageEl.inert = true;
  if (words) refresh();
  try {
    return await work;
  } finally {
    if (wait === mine) {
      wait = null;
      pageEl.inert = false;
      if (words) refresh();
      if (inside && document.activeElement === document.body) pageEl.focus({ preventScroll: true });
    }
  }
}

/** Pages in the history that no longer fit the choices are passed over. Jobs are only shown again when finished. */
function fits({ id, reading }) {
  // A real PC has a guide only with its finished files.
  if (reading) return usable() && (state.pc.demo || (state.built && !!state.drive));
  if (id === "repair") return state.mac && !!state.area.repair;
  if (AREA.some(([one]) => one === id)) return state.mac;
  if (id === "welcome") return true;
  if (id === "editor") return !!state.editor;
  if (BACK.includes(id)) return { return: !!state.from, plug: true, why: !!state.why, shown: !!state.why?.question, none: !!state.why?.question, answer: !!state.why && !!state.answer, reason: !!state.why && !!state.reason, again: !!state.fixed, updated: !!state.updated && !!state.editor }[id];
  if (id === "check") return state.checked;
  if (id === "terms") return usable();
  if (id === "choose") return usable() && state.agreed;
  if (id === "ports") return usable() && state.agreed && !!state.ports && sure();
  if (id === "build") return state.built && state.builds[choices()].here;
  if (id === "files") return state.built && !state.pc.demo;
  // With files that have other USB ports than the person wants, only a question leads there.
  if (id === "macos") return state.built && state.macos && !app.isOld();
  if (id === "usb") return state.built && (state.pc.demo || state.macos) && !app.isOld();
  if (id === "write") return state.written && (state.pc.demo || !!state.result);
  if (id === "key") return state.written && key.isAsked(app);
  if (["works", "graphics", "patch", "fix", "finish"].includes(id)) {
    if (!canWork() || state.works?.choice !== choices()) return false;
    const { view } = state.works;
    return { works: true, graphics: !!view.graphics, patch: !!view.graphics, fix: !!state.fix, finish: view.done }[id];
  }
  return state.written;
}
/** macOS can run on this PC already: the stick is finished, or the files are from an earlier time. */
const canWork = () => state.built && !!state.drive && (state.written || (!state.pc.demo && !state.builds[choices()].here));
/** Back can lead there. The pages between two visits of one page may not fit any more, and then it would lead to itself. */
const leadsBack = (entry) => fits(entry) && (entry.id !== here.id || entry.reading !== here.reading);
const before = () => past.findLast(leadsBack);
const next = () => (ahead.length && fits(ahead.at(-1)) ? ahead.at(-1) : null);

function draw(still) {
  cleanup?.();
  cleanup = null;
  const mine = ++turn;
  const cls = esc(val(page.cls) ?? "");
  pageEl.innerHTML = `<div class="in ${cls}" ${still ? 'style="animation:none"' : ""}>${page.view(app)}</div>`;
  refresh();
  return () => {
    const end = page.mount?.(pageEl.firstElementChild, app);
    if (typeof end !== "function") return;
    if (mine === turn) cleanup = end;
    else end();
  };
}
function show(entry, back = false) {
  cleanup?.();                        // while the old page is still the current one
  cleanup = null;
  // A stick that is plugged in from now on does not count. After a failure the list is needed again.
  if (state.pc && !state.pc.demo && ["usb", "write"].includes(here.id) && !["usb", "write"].includes(entry.id)) core.closeSticks().catch(console.error);
  shown++;                            // a page that is only drawn again does not count
  here = entry;
  page = PAGES[entry.id];
  root.dataset.page = entry.id;
  Object.assign(state, { reading: entry.reading, busy: false });
  shownAt = performance.now();
  root.classList.toggle("welcome", page === welcome);
  pageEl.classList.toggle("back", back);
  if (page === welcome) pageEl.setAttribute("data-tauri-drag-region", "deep");
  else pageEl.removeAttribute("data-tauri-drag-region");
  const mount = draw(false);
  pageEl.scrollTop = 0;
  pageEl.focus({ preventScroll: true });
  const title = val(page.title), head = pageEl.querySelector("h2")?.textContent;
  app.say(head && head !== title ? `${title}. ${head}` : title);
  mount();
}
function visit(id, reading = false) {
  if (id === "build" && !state.pc.demo && !sure()) id = "choose";
  if (id === "welcome") [past, ahead] = [[], []];
  else if (id !== here.id || reading !== here.reading) {
    past.push(here);
    ahead = [];
  }
  show({ id, reading });
}
function backward() {
  while (past.length && !leadsBack(past.at(-1))) past.pop();
  ahead.push(here);
  show(past.pop() ?? HOME, true);
}
function forward() {
  const to = next();
  if (!to) return;
  past.push(here);
  ahead.pop();
  show(to);
}
/** Shows the check page as the first page after the welcome page. */
function restart() {
  [past, ahead] = [[HOME], []];
  show({ id: "check", reading: false });
}
const firstPage = (step) => ["check", state.agreed ? "choose" : "terms", state.built && !state.pc.demo ? "files" : "build", fits({ id: "write" }) ? "write" : "usb", !state.key && fits({ id: "key" }) ? "key" : "settings"][step];

// ---------------------------------------------------------------- what pages may use
const app = {
  state, locked, hold,
  /** This system can be checked. The sample PCs need no check. */
  canCheck: () => !!state.sample || state.system.check,
  go: (id) => visit(id, state.reading && GUIDE.includes(id)),
  /** The Back button of a page goes to the step before it. The arrows in the toolbar follow the history. */
  back() {
    const order = Object.keys(PAGES).filter((id) => id !== "editor" && !BACK.includes(id)), at = order.indexOf(here.id);
    const id = order.findLast((p, i) => i < at && fits({ id: p, reading: here.reading }));
    const last = before();
    if (here.reading || last?.id === id) return backward();
    past.push(here);
    ahead = [];
    show({ id: id ?? "welcome", reading: false }, true);
  },
  /** The page before this one in the history. */
  backward,
  cameFrom: (id) => before()?.id === id,
  /** The next page takes the place of this one, so Back passes it over. */
  replace(id) {
    ahead = [];
    show({ id, reading: false });
  },
  toStick: () => toStick(app),
  /** After a restart of the PC: checks it again and finds the files that are on the last installer drive. "ready" is as
   * after the USB stick. "new": there are no such files, and the page with the check is open. Null: the person has closed a
   * question about this PC. */
  async resume() {
    const { release, drive } = state;
    if (state.built && drive) {        // nothing was closed in between
      state.made[choices()] ??= { result: null };
      app.sync();
      return "ready";
    }
    const pc = await hold(look(), "Checking this PC...");
    if (!pc) return null;
    take(pc);
    state.checked = true;
    const last = usable() ? await hold(core.lastFiles(pc.id, true).catch(() => null)) : null;
    state.last = last;
    if (!last?.on_drive || !last.drive) {
      restart();
      return "new";
    }
    [past, ahead] = [[HOME], []];
    chooseLast();
    state.made[choices()] = { result: null };
    app.sync();
    return "ready";
  },
  /** The person was sent into the BIOS and is back. The guide opens where they left it, with what this PC says now. If
   * it was for one setting after macOS had stopped, the question is how it went: "Did macOS start?" is open already, and
   * without it the drive says which setting that was. */
  async backFromBios({ from }) {
    if (from === "answer") return state.from ? null : findOut(app);
    if (await app.resume() !== "ready") return;
    try {
      await hold(load(app));
    } catch {
      return app.filesGone();
    }
    app.go("settings");
  },
  refresh,
  has: (id) => id in PAGES,
  onPage: (id) => here.id === id,
  /** The finished files were changed, or an agent has made new ones, so what is said about them is new too. */
  async newAdvice() {
    const { pc } = state, made = state.builds[choices()], before = made?.old ?? null;
    if (pc.demo || !made) return;
    const last = await core.lastFiles(pc.id, false, state.release).catch(console.error);
    if (last?.release !== state.release || last.drive !== state.drive) return;
    const old = last.old_ports;
    Object.assign(made, { advice: last.advice, edited: last.edited, old, wanted: !!made.wanted && old === before });
    app.sync();
    if (here.id === "files" && old !== before) app.redraw();
  },
  /** The finished files have other USB ports than the person wants, and they have not said that they want them anyway. */
  isOld() {
    const made = state.builds[choices()];
    return !!made?.old && !made.wanted;
  },
  /** Makes the page like its view and keeps what is the same, so that a press or a typed text is not lost. */
  update() {
    const next = document.createElement("template"), inner = pageEl.firstElementChild;
    next.innerHTML = page.view(app);
    const at = document.activeElement, sent = at.dataset.sent === at.value;   // or the person is still typing
    delete at.dataset.sent;
    renew(inner, next.content);
    for (const field of inner.querySelectorAll("input[value]")) {
      if (field !== at || sent) field.value = field.getAttribute("value");
    }
    for (const list of inner.querySelectorAll("select")) list.value = list.querySelector("[selected]")?.value ?? list.value;
    refresh();
  },
  redraw(top) {
    const spots = () => [...pageEl.querySelectorAll("button, input, select, textarea, summary")];
    const at = spots().indexOf(document.activeElement), inside = pageEl.contains(document.activeElement);
    const mount = draw(true);
    if (top) pageEl.scrollTop = 0;
    if (inside) ((!top && spots()[at]) || pageEl).focus({ preventScroll: true });
    mount();
  },
  /** The table of the USB ports has changes that are not saved. They stay when the person leaves the page, so this counts
   * on every page, until the person says that they build without them. */
  unsavedPorts: false,
  keepUnsaved(on) {
    if (app.unsavedPorts === on) return;
    app.unsavedPorts = on;
    app.guard(false);                   // the table counts there by itself
  },
  /** Something would be lost if the window closed now. */
  guard: (on) => guardClose(on).catch(console.error),
  leaveEditor() {
    Object.assign(state, { editor: null, updated: null });
    app.guard(false);
    while (past.length && !fits(past.at(-1))) past.pop();
    ahead = [];
    show(past.pop() ?? HOME, true);
  },
  /** The person has saved startup files in the editor. `used`: these are the ones that the other pages use, for this
   * version. A stick from before has the old files. */
  filesEdited(used) {
    state.area.updates = null;          // what is new is not the same any more, also after going back
    if (!used) return;
    for (const [key, made] of Object.entries(state.builds)) if (key.startsWith(`${used.release} `)) made.edited = used.edited;
    if (state.last?.release === used.release) state.last.edited = used.edited;
    if (state.pc && !state.pc.demo) state.made = {};
    app.sync();
  },
  say(text) {
    $("live").textContent = "";
    clearTimeout(saying);
    saying = setTimeout(() => { $("live").textContent = text; }, 60);
  },
  setBusy(on) {
    state.busy = on;
    refresh();
    if (!on) dropQuestion?.();
    guardClose(on && page === write && state.pc.demo).catch(console.error);
  },
  /** After every change of the terms, the version, the drive or the stick. Going back to an earlier choice brings its result back. */
  sync() {
    const made = state.builds[choices()];
    state.built = state.agreed && !!made && !state.making;
    state.advice = made?.advice ?? null;
    const stick = state.pc?.demo ? state.made[state.stick] : state.made[choices()];
    state.written = state.built && !!stick && (!state.pc.demo || stick.is === choices());
    state.result = stick?.result ?? null;
    state.macos = state.built && state.gotFor === state.release;
    refresh();
  },
  /** The installer drive is no good, so it has to be made again. `files`: the startup files too. */
  noDrive(files) {
    delete state.made[choices()];
    if (files) delete state.builds[choices()];
    app.sync();
  },
  /** The version and the drive as one key. */
  choice: () => choices(),
  /** The jobs report here when they start (done = false) and when they are finished. Finished files stay until new ones are ready. */
  job(id, done, result = null) {
    const now = choices(), { demo } = state.pc;
    if (id === "macos") Object.assign(state, { gotFor: done ? state.release : null, gotMacos: result, gotWhole: done && state.whole });
    else if (id === "build" && done) {
      // The core knows only the last files of each version, and a stick with the ones before is out of date.
      if (!demo) for (const old of Object.keys(state.builds)) if (old.startsWith(`${state.release} `)) delete state.builds[old];
      delete state.made[now];
      // These are the ones that were replaced. The check page asks for the new ones.
      if (state.last?.release === state.release) state.last = null;
      Object.assign(state, { making: false, wanted: null, about: "next", builds: { ...state.builds, [now]: { advice: result, here: true } } });
    } else if (id === "write") {
      // They are about the drive from before. pages/return.js asks the core for the new one.
      // New startup files on the same stick install nothing, so macOS is still there after them.
      Object.assign(state, { from: null, why: null, place: null, fixed: null, runs: app.runs() && !!state.order && state.order.how !== "erase" });
      if (demo) state.made[state.stick] = done ? { is: now, name: state.pc.choices.find((c) => c.id === state.release).name } : null;
      // It may be the stick that was made for another version, and nobody can tell. So only the last one counts.
      else state.made = done ? { [now]: { result, whole: !!result?.whole } } : { was: state.made };
    }
    app.sync();
  },
  /** The job of a stick has failed. If nothing on it was changed, the one from before is still good. */
  stickFailed(error) {
    if (state.pc.demo) return;
    // Words instead of a failure: the job did not even begin.
    state.made = typeof error === "string" || error?.stick === "nothingChanged" ? state.made.was ?? {} : {};
    app.sync();
  },
  /** The USB ports were checked again, so no finished files have the result. */
  newPorts() {
    for (const made of Object.values(state.builds)) Object.assign(made, { old: "chosen", wanted: false });
  },
  /** After the stick. The question about the Windows key is only for a PC that may have Windows. */
  toGuide: single(async () => {
    if (state.runs && !state.pc.demo) return openWorks(app);
    try {
      await hold(load(app));
    } catch (error) {
      return state.pc.demo ? app.fail(error) : app.filesGone();
    }
    state.reading = false;              // the step in the sidebar also leads here from the guide
    app.go(!state.key && key.isAsked(app) ? "key" : "settings");
  }),
  /** macOS is installed and has started, as far as the person has said it. */
  runs: () => state.runs || (state.works?.choice === choices() && state.works.view.checks.some((c) => c.answer !== null)),
  /** False if somebody has moved, changed or deleted the finished files. */
  async filesThere() {
    return !state.drive || hold(load(app, true)).then(() => true, () => false);
  },
  async filesGone() {
    const yes = await app.sheet({
      title: "Make the startup files again?",
      body: "The folder is not there any more, or something in it has changed. Do you want to make the files again?",
      buttons: [{ label: "Not Now", value: false }, { label: "Make the Files Again", kind: "primary", value: true }],
      cancel: false,
    });
    return app.makeAgain(yes);
  },
  /** The same files once more, because the old ones can't be used. */
  async makeAgain(yes = true) {
    const tries = state.advice?.tries.filter((t) => t.used).map((t) => t.id) ?? [], { drive } = state, now = choices();
    // With a question in between the files stay until the new ones are begun. Whoever says no still has them.
    const giveUp = () => { delete state.builds[now]; };
    if (!yes) giveUp();
    if (yes && drive && !sure()) {
      giveUp();
      state.wanted = { choice: choices(), tries };
      app.sync();                       // Back must not lead to files that are given up
      return app.go("choose");
    }
    const start = yes && drive && await askTable(app) && await askStart(app);
    if (start) {
      giveUp();
      state.tries = tries;
    }
    app.sync();
    if (start) app.go("build");
    else if (yes && !drive) await needDrive(app);
    else if (!fits(here)) app.go("choose");
  },
  /** A second press while the first check still runs does nothing. */
  checkAgain: once(async () => {
    if (!app.canCheck()) return;
    if (state.built && !await app.sheet({
      title: "Check this PC again?",
      body: state.pc.demo ? `Your choices are cleared, and you make the startup files${state.written ? " and the USB stick" : ""} again.`
        : "Your choices are cleared. Your finished startup files stay where they are.",
      buttons: [{ label: "Check Again", value: true }, { label: "Cancel", kind: "primary", value: false }],
      cancel: false,
    })) return;
    const pc = await hold(look(), state.sample ? "" : "Checking this PC...");
    if (!pc) return;
    take(pc);
    restart();
  }),
  /** The number of cores can be told later, and changed. The files depend on it, so every decision starts again. */
  tellCores: once(async () => app.changed(await tellCores(app, state.pc, state.opened))),
  tellDisplay: once(async () => app.changed(await app.hold(tellDisplay(app, state.pc)))),
  /** The same PC with another answer. Everything that was decided for the last one is gone. */
  changed(pc) {
    if (!pc || pc === state.pc) return;
    take(pc, state.opened);
    state.checked = true;
    [past, ahead] = [[HOME], []];
    show({ id: "check", reading: false });
  },
  /** Looks for finished files from before. They are only an offer, so an error is no reason for a sheet. */
  async findLast() {
    const { pc } = state;
    if (pc.demo || state.opened || !usable()) return;
    const last = await core.lastFiles(pc.id).catch(console.error);
    if (pc !== state.pc || state.busy) return;
    state.last = last ?? null;
    app.sync();
  },
  /** The files page again, without a new build. The person has agreed to the terms before these files were made. */
  async openLast() {
    chooseLast();
    app.go("files");
    await askRenew(app);
  },
  saveReport: once(async () => {
    const name = await core.saveReport(state.pc.id);
    if (name) await app.sheet({
      title: "Report saved",
      body: `${name} is now in the folder you chose.`,
      buttons: [{ label: "OK", kind: "primary", value: null }],
    });
  }),
  openReport: once(async () => {
    const asked = shown, found = await core.openReport();
    if (!found || asked !== shown) return;
    if (state.built && !state.pc.demo && !await app.sheet({
      title: "Open this report?",
      body: "Hackbook then shows the PC in the report, and your choices for this one are cleared. Your finished startup files stay where they are.",
      buttons: [{ label: "Cancel", value: false }, { label: "Open", kind: "primary", value: true }],
      cancel: false,
    })) return;
    const pc = await complete(found, true);
    if (!pc || asked !== shown) return;     // the person has gone on in the meantime
    take(pc, true);
    restart();
  }),
  async useSample(name) {
    const pc = await core.sample(name);
    state.sample = name;
    take(pc);
    restart();
  },
  printGuide: once(() => printGuide(app)),
  /** Leaves the guide that was opened from the sidebar. */
  doneReading() {
    while (past.length && (past.at(-1).reading || !fits(past.at(-1)))) past.pop();
    ahead = [];
    show(past.pop() ?? HOME, true);
  },
  async startOver() {
    take(state.sample ? await core.sample(state.sample) : null);
    visit("welcome");
  },
};
function chooseLast() {
  const { release, drive, advice, edited, old_ports: old } = state.last;
  Object.assign(state, { release, drive, agreed: true, making: false, wanted: null, tries: [], about: "next" });
  state.confirmed = choices();
  // An agent can have made them after the ones that are known here.
  const made = state.builds[choices()] ??= { here: false };
  Object.assign(made, { advice, edited, old, wanted: !!made.wanted && made.old === old });
  app.sync();
}
const sheets = createSheets(app);
app.sheet = sheets.sheet;
app.fail = sheets.fail;

/** Runs an action and shows its error in plain words. */
const run = (act) => (async () => act?.())().catch(app.fail);
/** Ignores a second start while the first is still going, and shows its error. */
function once(act) {
  const one = single(act);
  return () => one().catch(app.fail);
}

// ---------------------------------------------------------------- sidebar, toolbar, bottom bar
/** A button is the same one only while it says the same. A press on "Stop" must not become one on "Back". `data-same` names
 * a part for good, whatever it says. A row with it stays the same one when another row comes in above it. */
const says = (n) => n.textContent.trim() || n.getAttribute("aria-label");
const alike = (a, b) => a.nodeName === b.nodeName && a.dataset?.same === b.dataset?.same && (a.nodeName !== "BUTTON" || !!a.dataset.same || says(a) === says(b));

/** Makes the content of `old` like that of `next`, and keeps what is there already. */
function renew(old, next) {
  let at = old.firstChild;
  const drop = (until) => { while (at !== until) { const gone = at; at = at.nextSibling; gone.remove(); } };
  for (const want of [...next.childNodes]) {
    let kept = at;
    while (kept && !alike(kept, want)) kept = kept.nextSibling;
    if (!kept) { old.insertBefore(want, at); continue; }
    drop(kept);
    at = kept.nextSibling;
    if (kept.isEqualNode(want)) continue;
    if (kept.nodeType !== Node.ELEMENT_NODE) { kept.data = want.data; continue; }
    for (const { name } of [...kept.attributes]) if (!want.hasAttribute(name)) kept.removeAttribute(name);
    for (const { name, value } of want.attributes) if (kept.getAttribute(name) !== value) kept.setAttribute(name, value);
    renew(kept, want);
  }
  drop(null);
}

/** Changes a bar only where it is different. A button that is drawn again while somebody presses it would lose the click.
 * Keeps the focus on the same button. */
function patch(el, html) {
  if (el.shown === html) return;
  const had = el.contains(document.activeElement) ? document.activeElement : null;
  const next = document.createElement("template");
  next.innerHTML = el.shown = html;
  renew(el, next.content);
  if (!had || (had.isConnected && !had.disabled)) return;
  const same = [...el.querySelectorAll("[data-do]:not(:disabled)")].find((b) => b.dataset.do === had.dataset.do);
  (same ?? pageEl).focus({ preventScroll: true });
}

const NOBODY = { report: { pc: "This PC", summary: "Not checked yet" }, choices: [], drive: null, demo: false };
const comesBack = ({ pc, name }) => ({ ...NOBODY, report: { pc, summary: `macOS ${name}` } });
/** A newer Hackbook is told at the bottom, on every page. It never opens anything by itself. */
const withNews = (html) => (app.newer ? html.replace('<div class="end">', `<div class="end news"><button class="newer" data-do="news" aria-label="Hackbook ${esc(app.newer)} is available. Get it">${icon("download", 18, 1.8)}<span><b>Hackbook ${esc(app.newer)}</b><small>is available</small></span>${icon("next", 13, 2.2)}</button>`) : html);
/** The sidebar in macOS. */
function area() {
  const { home } = state, bad = home?.rows.some((row) => row.state === "bad");
  const one = ([id, label, glyph]) => `<button data-do="area ${id}" ${page.area === id ? 'aria-current="page"' : ""} ${locked() ? "disabled" : ""}>${icon(glyph, 18, 1.8)}${label}${id === "repairs" && bad ? '<i class="needs" role="img" aria-label="needs a look"></i>' : ""}</button>`;
  return `<div class="pc"><img src="art/${kindOf(home)}-small.webp" alt=""><div><b>This PC</b><small>${esc(home?.specs || "macOS")}</small></div></div>
    <h2>Your Hackintosh</h2>
    ${AREA.map(one).join("")}
    <div class="gap"></div>
    <h2>Reference</h2>
    <button data-do="help">${icon("help", 18, 1.8)}Get Help</button>
    <div class="end"><button class="quiet" data-do="prefs">${icon("gear", 17, 1.7)}Settings</button></div>`;
}
function sidebar() {
  if (page.sidebar) return page.sidebar(app);
  if (state.mac) return area();
  const off = locked(), step = state.reading ? -1 : page.step, { report, choices, drive, demo } = state.pc ?? (BACK.includes(page.id) && state.from ? comesBack(state.from) : NOBODY);
  const blank = BACK.includes(page.id) && !state.pc;     // these pages can be open before a check
  const tried = state.works?.choice === app.choice() ? state.works.view : null, runs = app.runs();
  const done = tried?.done ? 6 : runs && state.pc ? 5 : state.written || (blank && state.from) ? 4 : state.built ? 3 : step >= 2 && !BACK.includes(page.id) ? 2 : usable() ? 1 : 0;
  // The guide of a real PC comes with the finished files, because they decide on the BIOS settings.
  const canRead = demo ? usable() && (state.release || choices.some((c) => c.recommended)) && (state.drive ?? drive) : state.built && state.drive;
  const row = (act, label, glyph, { on, disabled, past: tick } = {}) =>
    `<button data-do="${act}" ${on ? 'aria-current="page"' : ""} ${disabled ? "disabled" : ""} ${tick ? `aria-label="${label}, finished"` : ""}>${icon(glyph, 18, 1.8)}${label}${tick ? icon("check", 14, 2.4) : ""}</button>`;
  return `<div class="pc"><img src="art/${kindOf(state.pc ?? (blank ? state.from : null))}-small.webp" alt=""><div><b>${esc(report.pc)}</b><small>${esc(report.summary)}</small></div></div>
    <h2>Setup</h2>
    ${STEPS.map(([label, glyph], i) => row(`step ${i}`, label, glyph, { on: i === step, disabled: i !== step && (off || blank || (i === 5 ? !canWork() : i > (BACK.includes(page.id) ? done : Math.max(step, done)))), past: i < done })).join("")}
    <div class="gap"></div>
    <h2>Reference</h2>
    ${row("guide", "Guide", "book", { on: state.reading, disabled: off || !canRead })}
    ${row("report", "PC Report", "doc", { disabled: off || !state.checked })}
    ${row("help", "Get Help", "help")}
    <div class="end"><p class="demo">${demo ? "Demo with sample data. Nothing on this PC is changed." : "Before a USB stick is erased, Hackbook asks you."}</p>
    <button class="quiet" data-do="prefs">${icon("gear", 17, 1.7)}Settings</button></div>`;
}

const TOOLS = { again: ["Check Again", "again"], share: ["Save Report", "share"], print: ["Print the Guide", "print"], paper: ["Print These Pages", "print"] };
const tool = (act, label, glyph, off) => `<button data-do="${act}" aria-label="${label}" title="${label}" ${off ? "disabled" : ""}>${icon(glyph, 18, 1.8)}</button>`;
/** The buttons at both ends. A page can have its own. */
const ends = () => page.toolbar?.(app, tool) ?? {
  left: tool("back", "Back", "back", locked() || !before()) + tool("next", "Forward", "next", locked() || !next()),
  right: tools().map((t) => tool(t, ...TOOLS[t], locked())).join(""),
};
const toolbar = ({ left, right } = ends()) => `<div class="capsule">${left}</div>
  <div class="title"><h1>${esc(val(page.title))}</h1><p>${esc(val(page.subtitle) ?? "")}</p></div>
  ${right ? `<div class="capsule">${right}</div>` : ""}`;

const foot = () => `<p>${wait?.words ? `<span class="spin"></span>${esc(wait.words)}` : esc(val(page.status) ?? "")}</p>${(val(page.buttons) ?? []).map((b, i) => button(b.label, b.kind, `data-do="${i}" ${b.disabled || wait?.words ? "disabled" : ""}`)).join("")}`;

function refresh() {
  patch($("sidebar"), withNews(sidebar()));
  patch($("toolbar"), toolbar());
  patch($("foot"), foot());
}

const ACTS = {
  back: () => !wait && !locked() && before() && backward(),
  next: () => !wait && !locked() && forward(),
  again: () => app.checkAgain(),
  share: () => app.saveReport(),
  print: () => app.printGuide(),
  paper: () => printFiles(app),
  guide: () => !locked() && !state.reading && visit("settings", true),
  report: () => !locked() && page !== check && visit("check"),
  news: () => core.showNewerVersion(),
  help: () => openHelp(app),
  prefs: () => openSettings(app),
};
function press(name) {
  const [act, step] = name.split(" ");
  if (name === "step 5") return locked() || !canWork() || (here.id === "works" && !here.reading) || run(() => openWorks(app));
  if (act === "news") return run(ACTS.news);
  if (act === "area") return wait || locked() || here.id === step || visit(step);
  if (wait && !["help", "prefs"].includes(act)) return;
  if (page.press) return run(() => page.press(app, name));
  if (act !== "step") return run(ACTS[act]);
  const id = firstPage(step);
  if (locked() || (id === here.id && !here.reading)) return;
  // The build page starts at once. Only the questions before it lead there.
  if (id === "build" && !fits({ id })) return;
  if (step === "4" && BACK.includes(here.id) && !state.written) return;
  run(async () => {
    if (page === check && step === "1") return goOn(app);
    // How to install is asked only until macOS is here for the answer.
    if (step === "3" && id === "usb" && !await askOld(app)) return null;
    if (step === "3" && id === "usb") return state.macos && state.gotWhole === state.whole ? app.go("usb") : toStick(app);
    return step === "4" ? app.toGuide() : visit(id);
  });
}
for (const bar of ["sidebar", "toolbar"]) $(bar).addEventListener("click", (e) => {
  const b = e.target.closest("[data-do]");
  if (b) press(b.dataset.do);
});
$("sidebar").addEventListener("input", (e) => page.search?.(app, e.target.value));
// Return starts the search and not the button of the page.
$("sidebar").addEventListener("keydown", (e) => {
  if (!e.target.matches("input") || !["Enter", "Escape"].includes(e.key)) return;
  e.preventDefault();
  if (e.key === "Escape") e.target.value = "";
  page.search?.(app, e.target.value);
});
$("foot").addEventListener("click", (e) => {
  const b = e.target.closest("[data-do]");
  // The second click of a double click must not press the next page's button.
  if (!b || wait || performance.now() - shownAt < 350) return;
  const chosen = val(page.buttons)[b.dataset.do];
  if (chosen && !chosen.disabled) run(chosen.act);
});

// ---------------------------------------------------------------- appearance
const darkDesk = matchMedia("(prefers-color-scheme: dark)");
const paint = () => { root.dataset.theme = app.appearance === "system" ? (darkDesk.matches ? "dark" : "light") : app.appearance; };
app.appearance = "system";
try {
  const kept = localStorage.getItem("appearance");
  if (["light", "dark"].includes(kept)) app.appearance = kept;
} catch { /* the choice is then not kept */ }
app.setAppearance = (look) => {
  app.appearance = look;
  try { localStorage.setItem("appearance", look); } catch { /* same here */ }
  paint();
};
/** Switches in the settings that count for the next files that are made. `pictures`: the start menu has pictures; off: OpenCore's list of words.
 *  `logs`: OpenCore writes a file about every start to the stick. `news` counts for Hackbook itself: ask for new versions. */
const CHOICES = { pictures: ["menu", "pictures", "words"], logs: ["logs", "on", "off"], news: ["news", "on", "off"] };
for (const [name, [key, , off]] of Object.entries(CHOICES)) {
  app[name] = true;
  try { app[name] = localStorage.getItem(key) !== off; } catch { /* then it is on */ }
}
app.choose = (name, yes) => {
  const [key, on, off] = CHOICES[name];
  app[name] = yes;
  try { localStorage.setItem(key, yes ? on : off); } catch { /* the choice is then not kept */ }
};
/** Asks for a new version once a day. The first page says so, and nothing else waits for it. */
app.newer = null;
async function lookForNews() {
  if (!app.news) return;
  const DAY = 24 * 60 * 60 * 1000;
  let known = null, ask = true;
  try {
    known = localStorage.getItem("newest");
    const passed = Date.now() - Number(localStorage.getItem("asked"));
    ask = !(passed >= 0 && passed < DAY);
  } catch { /* then it is asked at every start */ }
  app.newer = await core.newerVersion(known, ask);
  try {
    if (ask) localStorage.setItem("asked", String(Date.now()));
    if (app.newer) localStorage.setItem("newest", app.newer);
  } catch { /* same here */ }
  if (app.newer) page === welcome ? app.redraw() : app.refresh();
}
/** The person wants to see external hard drives and SSDs when they choose the drive for the installer. */
app.external = false;
try { app.external = localStorage.getItem("external") === "yes"; } catch { /* then they stay hidden */ }
app.setExternal = (yes) => {
  app.external = yes;
  try { localStorage.setItem("external", yes ? "yes" : "no"); } catch { /* the choice is then not kept */ }
  if (page === usb && !state.pc?.demo) app.redraw();
};
/** The downloads were deleted, so macOS has to come from Apple again. */
app.forgetMacos = () => {
  Object.assign(state, { gotFor: null, gotMacos: null });
  app.sync();
  if (page === usb && !state.pc?.demo) app.redraw();
  else if (!fits(here)) backward();
};
darkDesk.addEventListener("change", paint);
paint();

// ---------------------------------------------------------------- the window
let dropQuestion = null, asking = false, unguard = null, guarding = Promise.resolve();
/** While a stick is written, closing from the taskbar or with Alt+F4 asks first too. */
function guardClose(on) {
  guarding = guarding.catch(() => {}).then(async () => {
    on ||= app.unsavedPorts;
    if (on && !unguard) unguard = await appWindow.onCloseRequested((e) => { e.preventDefault(); closeWindow(); });
    else if (!on && unguard) {
      await unguard();
      unguard = null;
    }
  });
  return guarding;
}
const sheetOpen = () => $("sheet").classList.contains("open");
async function closeWindow() {
  if (watching) return;                // the sheet says that a stick is being made
  if (state.busy && page === write) {
    if (asking || state.stopping) return;
    asking = true;
    sheets.dismiss();                  // Help or Settings make room for the question
    const stop = await app.sheet({
      title: "Stop making the stick?",
      body: stopping(app),
      buttons: [{ label: "Stop", kind: "danger", value: true }, { label: "Keep Going", kind: "primary", value: false }],
      cancel: false,
      mount: (el, close) => { dropQuestion = () => close(false); },    // the stick is finished
    });
    dropQuestion = null;
    asking = false;
    if (!stop) return;
    // A real stick first comes to a safe end, and then the window closes.
    if (!state.pc.demo) return stopStick(app, true);
    await core.stop();
  }
  // Startup in macOS changes the same files on a page of its own.
  if (page === editor || (state.editor && (state.editor.frame.changes || state.editor.typing))) {
    if (sheetOpen() || wait || asking) return;
    asking = true;
    const yes = await mayClose(app).finally(() => { asking = false; });
    if (!yes) return;
  }
  // A name can still be on the way. Without an answer it counts as not saved.
  await Promise.race([settled(), new Promise((go) => setTimeout(go, 1000))]);
  if (app.unsavedPorts) {
    if (asking) return;
    asking = true;
    sheets.dismiss();                  // another question makes room for this one
    const yes = await app.sheet({
      title: "Close without saving your USB ports?",
      body: "Your switches and names are not saved yet, and they are lost if you close now. To keep them, choose Continue on the page USB Ports.",
      buttons: [{ label: "Don't Save", kind: "danger", value: true }, { label: "Cancel", kind: "primary", value: false }],
      cancel: false,
    }).finally(() => { asking = false; });
    if (!yes) return;
    app.unsavedPorts = false;
  }
  await guardClose(false).catch(console.error);
  await appWindow.close();
}

const LIGHTS = [
  ["Close", "#f0695e", "M1.5 1.5L6.5 6.5M6.5 1.5L1.5 6.5", closeWindow],
  ["Minimise", "#f8bf3c", "M1 4H7", () => appWindow.minimize()],
  ["Zoom", "#62c654", "M4 1V7M1 4H7", () => appWindow.toggleMaximize()],
];
$("lights").innerHTML = LIGHTS.map(([label, colour, path]) =>
  `<button aria-label="${label}" style="background:${colour}"><svg width="8" height="8" viewBox="0 0 8 8" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" aria-hidden="true"><path d="${path}"/></svg></button>`).join("");
[...$("lights").children].forEach((b, i) => b.addEventListener("click", () => run(LIGHTS[i][3])));

// Edges: 8 px bands on the line of the window, which sits 32 px inside. Corners: 16 px.
const MID = "calc(100% - 84px)", IN = "42px", OUT = "26px";
const GRIPS = [
  ["North", "ns", { left: IN, top: OUT, width: MID, height: "8px" }], ["South", "ns", { left: IN, bottom: OUT, width: MID, height: "8px" }],
  ["West", "ew", { left: OUT, top: IN, width: "8px", height: MID }], ["East", "ew", { right: OUT, top: IN, width: "8px", height: MID }],
  ["NorthWest", "nwse", { left: OUT, top: OUT }], ["SouthEast", "nwse", { right: OUT, bottom: OUT }],
  ["NorthEast", "nesw", { right: OUT, top: OUT }], ["SouthWest", "nesw", { left: OUT, bottom: OUT }],
];
for (const [side, way, place] of GRIPS) {
  const grip = $("grips").appendChild(document.createElement("i"));
  Object.assign(grip.style, { width: "16px", height: "16px", cursor: `${way}-resize`, ...place });
  grip.addEventListener("mousedown", (e) => {
    if (e.button) return;
    e.preventDefault();
    appWindow.startResizeDragging(side).catch(console.error);
  });
}
const float = (on) => root.classList.toggle("floating", on);

root.classList.toggle("mac", mac);        // macOS draws only the shadow

for (const bar of ["sidebar", "toolbar"]) $(bar).setAttribute("data-tauri-drag-region", "deep");
$("sidebar").setAttribute("aria-label", "Steps and reference");
pageEl.style.outline = "none";
addEventListener("blur", () => root.classList.add("inactive"));
addEventListener("focus", () => root.classList.remove("inactive"));

// ---------------------------------------------------------------- keyboard and mouse
const writing = (el) => el instanceof Element && el.matches('input[type="text"], textarea');
const EDIT = ["a", "c", "v", "x", "y", "z", "backspace", "delete", "home", "end", "arrowleft", "arrowright", "arrowup", "arrowdown"];
const offers = (t) => !locked() && tools().includes(t);

/** The action behind a shortcut, or nothing. */
function shortcut(e, k, mod) {
  if (page === editor && !wait) {
    if ((e.altKey && !mod && k === "arrowleft") || (mod && k === "[")) return () => editor.back(app);
    // In a field, these keys belong to the text.
    const own = mod && !e.altKey && !(writing(e.target) && EDIT.includes(k)) && editor.keys(app, k, e.shiftKey);
    if (own) return own;
  }
  if (e.altKey && !mod) return { arrowleft: ACTS.back, arrowright: ACTS.next }[k];
  if (mod && !e.altKey && !e.shiftKey) {
    if (k === "[" || k === "]") return k === "[" ? ACTS.back : ACTS.next;
    if (k === ",") return ACTS.prefs;
    if (k === "p") return offers("print") ? ACTS.print : offers("paper") && ACTS.paper;
    if (k === "r") return offers("again") && ACTS.again;
  }
  if (mod || e.shiftKey || e.altKey) return null;
  if (k === "f5") return offers("again") && ACTS.again;
  if (k === "f1") return ACTS.help;
  return null;
}
// Sheets move the focus themselves, and the web view then draws no ring.
document.addEventListener("keydown", (e) => { if (e.key === "Tab") root.classList.add("keys"); }, true);
document.addEventListener("mousedown", () => root.classList.remove("keys"), true);
document.addEventListener("keydown", (e) => {
  if (e.isComposing) return;
  const k = e.key.toLowerCase(), mod = e.ctrlKey || (mac && e.metaKey);
  // The web view has its own reload, find, print, zoom and history keys. None of them belong here.
  const typing = writing(e.target) && EDIT.includes(k);
  const own = (mod && !(e.ctrlKey && e.altKey) && !typing) || (e.altKey && /^(arrow|home)/.test(k)) || /^(f\d+|browser.*)$/.test(k);
  if (own && !(e.altKey && k === "f4")) e.preventDefault();

  if (mod && !e.altKey && !e.shiftKey && (k === "w" || k === "q")) return e.repeat || run(closeWindow);
  if (sheets.keydown(e)) return;
  if (e.key === "Enter" && !mod && !e.altKey && !e.defaultPrevented) {
    if (e.repeat) return e.preventDefault();
    if (e.target.closest?.("button, summary, select, textarea")) return;
    e.preventDefault();
    const primary = [...document.querySelectorAll("#foot .primary, #page .primary")].find((b) => !b.disabled && b.offsetParent);
    return primary?.click();
  }
  const act = !e.repeat && shortcut(e, k, mod);
  if (act) run(act);
});

const block = (e) => e.preventDefault();
for (const type of ["dragstart", "dragover", "drop", "gesturestart"]) document.addEventListener(type, block);
document.addEventListener("contextmenu", (e) => { if (!writing(e.target)) block(e); });
document.addEventListener("wheel", (e) => { if (e.ctrlKey) block(e); }, { passive: false });
// Side buttons of the mouse go back and forward, and a middle click does not scroll.
document.addEventListener("mousedown", (e) => { if (e.button > 2 || (e.button === 1 && !writing(e.target))) block(e); });
document.addEventListener("mouseup", (e) => {
  if (e.button !== 3 && e.button !== 4) return;
  block(e);
  if (page === editor) return sheetOpen() || wait || e.button === 4 || run(() => editor.back(app));
  if (!sheetOpen()) run(e.button === 3 ? ACTS.back : ACTS.next);
});

// ---------------------------------------------------------------- start
let trouble = null, watching = false, inBios = null;
core.onFrame(float).catch(console.error);
core.onCloseHeld(() => run(closeWindow)).catch(console.error);
try {
  [state.sample, state.system] = await Promise.all([core.demo(), core.system()]);
  const [pc, from] = await Promise.all([state.sample && core.sample(state.sample), state.sample ? null : core.starts.returning().catch(() => null), loadArt(), document.fonts.load("400 13px Inter").catch(() => {})]);
  take(pc);
  state.from = from;
  state.mac = !state.sample && await core.home.running();
  if (state.mac) HOME = { id: "overview", reading: false };
  if (!state.sample) inBios = await core.bios.back().catch(() => null);
  state.bios.restarted = !!inBios?.restarted;
  if (from) past = [HOME];
  show(from ? { id: "return", reading: false } : HOME);
} catch (error) {
  trouble = error;
}
// The window stays hidden until this call, so it is made even when something failed.
try { float(await core.ready()); } catch (error) { trouble ??= error; }
root.classList.toggle("inactive", !document.hasFocus());
if (trouble) app.fail(trouble);
else run(await core.redrawn().catch(() => false) ? afterRedraw : afterStart);

/** The program may have ended while a stick was made. Nobody should use that stick. */
async function afterStart() {
  if (state.mac) await lookAgain(app).catch(app.fail);
  if (!state.sample) lookForNews().catch(console.error);
  const told = state.sample ? null : await core.lastStick();
  if (told) await app.sheet({ ...told, buttons: [{ label: "OK", kind: "primary", value: null }] });
  // After an hour or more they may have done something else in between. Then the first page asks.
  if (inBios?.soon && !state.mac && !state.pc) await app.backFromBios(inBios);
}

/** Everything that this page knew is gone. A stick is made all the same, so the person sees here how it goes on. */
async function afterRedraw() {
  const words = "The part that draws the window stopped unexpectedly.";
  let tell = null, last = null;
  const known = await core.watchStick((event) => { last = event; tell?.(event); });
  if (!known) return app.sheet({
    title: "Hackbook had to start its window again",
    body: `${words} If files were being made, that was stopped too. Files that were already finished are still there: check this PC again to get back to them.`,
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
  watching = true;
  await app.sheet({
    title: "Your USB stick is still being made",
    body: `${words} The stick is not harmed by that. Leave it plugged in and wait here.`,
    html: '<div class="meter" role="progressbar" aria-label="Making the USB stick" aria-valuemin="0" aria-valuemax="100"><i></i></div><div class="under"><span></span><span></span></div>',
    buttons: [{ label: "OK", kind: "primary", value: "done", disabled: true }],
    mount(el, close, api) {
      const [step, left] = el.querySelector(".under").children, meter = el.querySelector(".meter");
      tell = ({ kind, data }) => {
        if (kind === "now") {
          meter.style.setProperty("--part", data.part);
          meter.setAttribute("aria-valuenow", Math.floor(data.part * 100));
          [step.textContent, left.textContent] = [data.title, [data.amount, data.left].filter(Boolean).join(", ")];
        }
        if (kind !== "finished" && kind !== "failed") return;
        el.querySelector("h2").textContent = data.title;
        el.querySelector("#sheet-body").textContent = [data.body, ...(data.notes ?? []).slice(0, 1).map((n) => `${n.title}. ${n.body}`)].join("\n\n");
        meter.remove();
        el.querySelector(".under").remove();
        watching = false;
        api.enable("done", true);
        el.querySelector(".btn").focus({ preventScroll: true });
        app.say(`${data.title}. ${data.body}`);
      };
      if (last) tell(last);
    },
  });
}

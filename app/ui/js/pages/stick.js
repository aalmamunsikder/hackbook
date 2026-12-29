// From the finished files to the USB stick: the notice about Apple, the list of sticks and the question before the erase.
// The jobs that follow are in work.js.
import * as core from "../core.js";
import { button, caution, esc, heading, icon, infoRow, lines, note, radio, single, small, stickTone, usbStick } from "../parts.js";
import { allowExternal, askLicence, askWay, needDrive, readNotes } from "../sheets.js";
import { showFiles } from "./files.js";
import { askOld } from "./ports.js";

const back = (app) => ({ label: "Back", disabled: app.state.busy, act: () => app.back() });
const chosen = ({ state }) => state.page?.list.find((s) => s.id === state.stick && s.state === "ready");
const pictureOf = (stick) => `<div class="pic"><img src="art/stick-${stickTone(stick)}.webp" alt=""></div>`;

/** The page after the finished files. macOS comes first, so that nothing is erased for a download that does not end. */
export const toStick = single(async (app) => {
  const { state } = app, { pc, release } = state;
  if (pc.demo) return app.go("usb");
  if (!state.drive) return needDrive(app);
  if (!state.built) return app.go("choose");       // no download for files that nobody has made
  if (!await askOld(app)) return;
  const about = await core.aboutMacos(pc.id, release);
  if (state.pc !== pc || state.release !== release) return;
  const before = state.macos ? state.gotWhole : null;
  // macOS runs already, so the stick only gets new startup files. What is on this PC is enough for that.
  const way = !about.whole ? false : app.runs() ? before ?? about.whole.here : await askWay(app, about, before ?? state.whole ?? about.whole.best);
  if (way === null) return;
  const wished = state.whole;
  state.whole = way;                    // the notice about the licence depends on it
  if (before === way) return app.go("usb");
  if (!(way ? about.whole : about).here && !about.agreed && !(state.licence = await askLicence(app, about))) {
    state.whole = wished;               // what is here stays, and so does what the pages say about it
    return;
  }
  Object.assign(state, { apple: about, gotFor: null });     // the page gets it for this way
  app.sync();
  app.go("macos");
});

/** What to do when there is no list. Decides by the kind, never by the words. */
function wayOn(app, { kind }) {
  if (kind === "no_files") return { label: "Make the Files Again", act: () => app.makeAgain() };
  if (kind === "no_macos") return { label: "Get macOS", act: () => { app.state.gotFor = null; app.sync(); return toStick(app); } };
  return { label: "Try Again", act: () => app.redraw() };
}
/** Hackbook can't make sticks here, or the system did not let it. */
const byHand = ({ state }) => state.refused ?? (state.page?.problem?.kind === "by_hand" ? state.page.problem : null);

// ---------------------------------------------------------------- the list
/** What a stick of the demo holds. It is known at once there. */
function demoText(s, app) {
  const holds = app.state.made[s.id];
  if (holds === null) return ["Not finished. Make it again before you use it.", "care"];
  if (holds?.is === app.choice()) return ["Ready. Your macOS installer is on this stick."];
  if (holds) return [`Holds an installer you made for ${holds.name}. It will be replaced.`, "care"];
  return s.files ? [`Has ${s.files} files. All of them will be erased.`, "care"] : ["This stick is empty."];
}

function card(s, app, isSmall) {
  const free = s.state === "ready", names = s.labels.map((l) => `\u201c${l}\u201d`).join(", ");
  const [text, tone] = s.external ? ["An external drive. All of it is erased, not only a part.", "care"] : s.files === undefined ? ["You see what is on it before anything is erased."] : demoText(s, app);
  const care = s.note ? `<small class="fate care">${esc(s.note.title)}</small>${small(s.note.body)}` : "";     // also one that can be used may have a bad cable
  const about = `${s.size}${s.letter ? `, drive ${s.letter}` : names ? `, named ${names}` : ""}`;
  const inside = `<div class="stage">${usbStick(stickTone(s))}</div>
    <div class="about"><b>${esc(s.name)}</b>${small(about)}${free ? small(text, `fate ${tone ?? ""}`) : ""}${care}</div>`;
  const cls = `stick ${isSmall ? "small" : ""}`;
  return free ? `<label class="${cls}">${radio("stick", s.id, s.id === app.state.stick, `${s.name}, ${about}. ${text}${s.note ? ` ${s.note.title}. ${s.note.body}` : ""}`)}${inside}<span class="radio"></span></label>`
    : `<div class="${cls} off">${inside}<span class="sign">${caution(18)}</span></div>`;
}

function know({ hidden, list }, app) {
  const demo = list[0]?.files !== undefined, external = hidden?.external && !app.external;
  return `<div class="group know">
    ${infoRow("shield", 22, "Every file is checked after writing", "Hackbook reads everything back, and adds the install guide.")}
    ${demo ? infoRow("again", 22, "Don't see your stick?", "Unplug it, wait a moment and plug it in again.") : ""}
    ${hidden ? infoRow("drive", 22, hidden.title, external ? "External drives often hold backups." : "Hackbook only offers USB drives that it is sure about.", (external ? button("Show Them...", "", "data-external") : "") + (external && hidden.reasons.length === 1 ? "" : button("Why?", "", "data-why"))) : ""}</div>`;
}

const waiting = (title, text) => `<div class="stage empty">${usbStick("graphite")}<div class="caption"><span class="spin"></span><b>${esc(title)}</b>${esc(text)}</div></div>`;

function view(app) {
  const { page } = app.state, stuck = byHand(app);
  if (stuck) return `${heading(stuck.title, stuck.body)}<h3 class="hand">Make the stick by hand</h3>${lines(stuck.by_hand ?? [], 1)}${app.state.gotWhole ? note("caution", "This stick needs internet", "Only Hackbook can put all of macOS on a stick. With one that you make by hand, the installer gets macOS from Apple.") : ""}`;
  if (!page) return `${heading("Choose your USB stick", "One moment.")}${waiting(app.external ? "Looking for USB drives" : "Looking for USB sticks", "This takes a few seconds.")}`;
  if (page.problem) return heading(page.title, page.body);
  const count = page.list.length, cards = page.list.map((s) => card(s, app, count > 2)).join("");
  if (!count) return `${heading(page.title, page.body)}${waiting(app.external ? "Waiting for a USB drive" : "Waiting for a USB stick", "It appears here by itself.")}${page.hidden ? know(page, app) : ""}`;
  return `${heading(page.title, page.body)}
    <div class="sticks ${count === 1 ? "one" : ""}"><div role="radiogroup" aria-label="USB stick">${cards}</div>${count === 1 ? know(page, app) : ""}</div>${count > 1 ? know(page, app) : ""}`;
}

// ---------------------------------------------------------------- before the erase
/** Our own stick can get new startup files without losing anything else. "erase" if the person wants that instead. */
const askUpdate = (app, look, drop) => app.sheet({
  wide: true,
  picture: pictureOf(look),
  title: `Use \u201c${look.name}\u201d, ${look.size}?`,
  body: `${look.title}. ${look.body}`,
  buttons: [
    { label: "Cancel", value: null },
    { label: "Erase It Instead...", value: "erase" },
    { label: look.offers[0] === "repair" ? "Repair Stick" : "Replace Startup Files", kind: "primary", value: look.offers[0] },
  ],
  mount: (el, close) => drop(close),
});

/** So long the button stays off, so that nobody erases a stick by a quick second click. */
const PAUSE = 2000;

const inside = (look) => `<div class="group holds"><b>${esc(look.title)}</b>${look.names.length ? `<ul>${look.names.map((n) => `<li>${esc(n)}</li>`).join("")}</ul>${look.more ? small(`and ${look.more} more`) : ""}` : ""}${look.body && (look.holds !== "files" || !look.names.length) && look.offers.length === 1 ? small(look.body) : ""}</div>`;

/** The one question before a stick is erased. Rust decides if the tick and the word are enough. */
const askErase = (app, look, answer, drop) => app.sheet({
  wide: true,
  picture: pictureOf(look),
  title: `Erase \u201c${look.name}\u201d, ${look.size}?`,
  html: `${inside(look)}<p>${esc(look.warning)}</p>${look.password ? `<p>${esc(look.password)}</p>` : ""}${look.ask ? `
    <label class="saved"><input class="hidden" type="checkbox"><span class="tick">${icon("check", 11, 3)}</span>${esc(look.tick)}</label>
    <label class="word" for="erase-word">Type ${esc(look.word)} to confirm</label><input type="text" id="erase-word" autocomplete="off" autocapitalize="off" spellcheck="false">` : ""}`,
  buttons: [{ label: "Erase and Create", kind: "danger", value: "erase", disabled: true }, { label: "Cancel", kind: "primary", value: null }],
  mount(el, close, api) {
    const field = el.querySelector("#erase-word"), box = el.querySelector(".saved input"), openedAt = performance.now();
    let asked = 0;
    drop(close);
    const test = async () => {
      const mine = ++asked;
      Object.assign(answer, { typed: field?.value ?? "", saved: !!box?.checked });
      api.enable("erase", false);
      if (performance.now() - openedAt < PAUSE) return;
      const enough = await core.mayErase(look.id, answer.typed, answer.saved).catch(() => false);
      if (mine === asked && el.isConnected) api.enable("erase", enough === true && (!look.ask || answer.saved));
    };
    setTimeout(test, PAUSE + 20);
    field?.addEventListener("input", test);
    box?.addEventListener("change", test);
    // Enter never erases, wherever the keyboard is. In the field and on the tick it does nothing.
    el.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" || e.target.closest(".btn:not(.danger), .panel[tabindex]:focus")) return;
      e.preventDefault();
      e.stopPropagation();
    });
    box?.focus({ preventScroll: true });
  },
});

const makeStick = single(async (app) => {
  // The last place to notice it, whatever way has led here.
  if (!await askOld(app)) return;
  const stick = chosen(app);
  if (!stick) return;                   // pulled out while the question was open
  const { state } = app, { id, external, ssd } = stick;
  let look, gone = false, close = null;
  const drop = (fn) => { close = fn; };
  state.stickLost = () => { gone = true; close?.("gone"); };
  app.setBusy(true);
  try {
    look = { ...await core.lookAtStick(id), external, ssd };
  } catch (failure) {
    if (failure?.kind === "by_hand") {
      state.refused = failure;
      return app.redraw();
    }
    return void await app.fail(failure);
  } finally {
    app.setBusy(false);
  }
  const answer = { typed: "", saved: false, how: look.offers[0] };
  let sure = gone ? "gone" : null;
  if (!sure && answer.how !== "erase") {
    sure = await askUpdate(app, look, drop);
    if (!sure) return;
    if (sure === "erase") [answer.how, sure] = ["erase", null];
  }
  if (!sure) sure = await askErase(app, look, answer, drop);
  state.stickLost = null;
  if (sure === "gone") return void await app.fail({ title: "The connection to the stick was lost", body: "Nothing on it was changed. It was taken out, or its cable or socket has a bad contact. Plug it straight into the PC, with another cable or in another socket if you can, and choose it again." });
  if (!sure) return;
  Object.assign(state, { look, order: answer, written: false });     // the write page starts the job
  app.go("write");
});

/** Nobody can check a stick that was made by hand, so the person says when it is ready. */
async function madeByHand(app) {
  if (await app.sheet({
    title: "Is the USB stick ready?",
    body: "Go on when all four steps are done. Hackbook can't check a stick that you make by hand.",
    buttons: [{ label: "Not Yet", value: false }, { label: "It Is Ready", kind: "primary", value: true }],
    cancel: false,
  })) {
    const { state } = app;
    // Without it only the question after the restart is missing.
    if (!state.pc.demo) await core.madeByHand(state.pc.id, state.release, state.drive).catch(console.error);
    app.job("write", true, null);
    await app.toGuide();
  }
}

// ---------------------------------------------------------------- the page
export const usb = {
  id: "usb",
  step: 3,
  cls: "choose-stick",
  title: "USB Stick",
  subtitle: ({ state: { pc, release } }) => `macOS ${pc.choices.find((c) => c.id === release)?.name ?? ""} for ${pc.report.pc}`,
  status(app) {
    if (byHand(app)) return "You can use any computer for this.";
    if (app.state.written) return "Your USB stick is ready. You can continue.";
    return app.state.busy ? "Looking at what is on the stick." : "The drives inside this PC are never changed.";
  },
  buttons(app) {
    const { state } = app, goOn = { label: "Continue", kind: "primary", disabled: state.busy, act: () => app.toGuide() };
    if (byHand(app)) return [
      back(app),
      { label: "Look Again", act: () => { state.refused = null; app.redraw(); } },
      { label: "Show Files", act: () => showFiles(app) },
      { label: "Show macOS", act: core.showMacos },
      { ...goOn, act: () => (state.written ? app.toGuide() : madeByHand(app)) },
    ];
    if (state.page?.problem) return [back(app), { kind: "primary", ...wayOn(app, state.page.problem) }];
    const make = (label, kind) => ({ label: state.busy ? "Looking..." : label, kind, disabled: state.busy || !chosen(app), act: () => makeStick(app) });
    return state.written ? [back(app), make(state.pc.demo ? "Make It Again..." : "Make Another Stick...", ""), goOn] : [back(app), make("Make USB Stick...", "primary")];
  },
  view,
  mount(el, app) {
    const { state } = app, { pc, release, drive } = state;
    let here = true, shown = JSON.stringify(state.page);

    /** Draws the list only if something came or went, and keeps the choice as long as the stick is there. */
    function update(page) {
      if (!here || JSON.stringify(page) === shown) return;
      const names = (state.page?.list ?? []).map((s) => s.id), at = el.contains(document.activeElement);
      shown = JSON.stringify(page);
      state.page = page;
      if (state.stick && !chosen(app)) {
        state.stick = null;
        state.stickLost?.();
      }
      el.innerHTML = view(app);
      if (at) (el.querySelector(":checked") ?? el.querySelector("[name=stick]") ?? el.closest("#page")).focus({ preventScroll: true });
      app.sync();
      const fresh = page.list.find((s) => !names.includes(s.id));
      app.say(fresh ? [fresh.name, fresh.size, fresh.note?.title].filter(Boolean).join(", ") : page.list.length ? `${page.list.length} USB sticks` : `${page.title}. ${page.body}`);
    }
    async function look() {
      update(await core.sticks(pc.id, release, drive, app.external));
      while (here && !state.page.problem) {
        const page = await core.waitForSticks();
        if (!page) return;                // the page was closed, or it is the demo
        update(page);
      }
    }
    el.addEventListener("change", (e) => {
      if (e.target.name !== "stick") return;
      state.stick = e.target.value;
      app.sync();
    });
    el.addEventListener("click", (e) => {
      if (e.target.closest("[data-external]")) allowExternal(app).catch(app.fail);
      if (e.target.closest("[data-why]")) readNotes(app, "Why some drives are hidden", state.page.hidden.reasons.map(({ count, title, body }) => ({ title: count > 1 ? `${title} (${count} drives)` : title, body }))).catch(app.fail);
    });
    if (!state.refused) look().catch((error) => here && app.fail(error));
    return () => {
      here = false;
      // An old list would show a stick that is gone.
      if (!pc.demo) state.page = null;
    };
  },
};

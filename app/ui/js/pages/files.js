// What to do with the finished startup files of a real PC, and the printed version.
import * as core from "../core.js";
import { button, esc, folds, heading, icon, lines, listing, note, words } from "../parts.js";
import { askStart, needDrive, readNotes } from "../sheets.js";
import { askTable, checkPorts } from "./ports.js";
import { toStick } from "./stick.js";
import { editMade } from "./editor.js";
import { findOut } from "./return.js";
import { startBuild } from "./choices.js";

const TABS = [["next", "What to do next"], ["bios", "PC settings"], ["tries", "If it does not start"]];
const nameOf = ({ pc, release }) => pc.choices.find((c) => c.id === release)?.name ?? "";
const usedOf = ({ advice }) => advice?.tries.filter((t) => t.used) ?? [];
const about = ({ state }) => TABS.find(([id]) => id === state.about)?.[0] ?? "next";

// ---------------------------------------------------------------- what to do next
/** More of them at once would only be scrolled past. The most important ones come first. */
const NOTES = 3;
/** The first step is to make the stick. */
const next = ({ next: steps, notes }, state) => `<div class="cols"><div>${lines(state.written ? steps.slice(1) : steps)}</div>
  ${notes.length ? `<aside aria-label="Good to know"><div class="group fold">${folds(notes.slice(0, NOTES))}</div>${notes.length > NOTES ? button(`${notes.length - NOTES} More...`, "", "data-more") : ""}</aside>` : ""}</div>`;

// ---------------------------------------------------------------- the BIOS
function bios({ bios: { must, check, save, open } }) {
  const list = (title, rows, from) => (rows.length ? `<h3>${title}</h3>${lines(rows, from)}` : "");
  const all = list("Must change", must, 1) + list("Change if you see it", check, must.length + 1);
  return `<div class="cols"><div>${all || note("about", "Nothing to change", "We found no setting that is in the way.")}</div>
    <aside>${note("about", "How to open the BIOS", open)}${note("check", save.title, save.detail)}</aside></div>`;
}

// ---------------------------------------------------------------- if it does not start
/** What the person sees, and under it the changes that may help, in the order to try them. */
function symptoms(tries) {
  const found = new Map();
  for (const t of tries.filter((t) => !t.used)) {
    const key = `${t.symptom} ${t.symptom_text}`;
    found.set(key, [...(found.get(key) ?? []), t]);
  }
  return [...found.values()];
}

function tries({ tries: all }) {
  const used = all.filter((t) => t.used), seen = symptoms(all);
  const press = (label, what, t) => button(label, "", `data-${what}="${esc(t.id)}" aria-describedby="try-${esc(t.id)}"`);
  // Several can say the same, such as the settings for the sound. Then the first one says it for all.
  const change = (t, i, list) => `<div class="try"><div id="try-${esc(t.id)}"><b>${esc(t.title)}</b>${t.body === list[i - 1]?.body ? "" : `<p>${esc(t.body)}</p>`}</div>${press("Try This...", "try", t)}</div>`;
  const symptom = (list, i) => `<details name="tries" ${i || used.length ? "" : "open"}><summary>${esc(list[0].symptom)}</summary><p>${esc(list[0].symptom_text)}</p>${list.map(change).join("")}</details>`;
  const sockets = `<details name="tries"><summary>A USB socket does not work</summary><p>macOS needs to know the USB ports of this PC. Plug a USB stick into each socket once, or choose the ports yourself, and Hackbook makes new files that fit.</p>${button("Check or Choose USB Ports...", "", "data-ports")}</details>`;
  const inUse = (t) => `<div class="row" role="listitem"><div id="try-${esc(t.id)}"><b>${esc(t.title)}</b><small>${esc(t.purpose)}</small></div>${press("Remove...", "remove", t)}</div>`;
  return `<div class="cols"><div>${seen.length ? `<h3>What do you see?</h3><div class="group fold tight">${seen.map(symptom).join("")}${sockets}</div>`
    : `${note("about", "Nothing more to try", "Hackbook has no other settings for this PC. If you know what to change, use Edit... below.")}<div class="group fold">${sockets}</div>`}</div>
    ${used.length ? `<aside><h3>In your files now</h3><div class="group used" role="list">${used.map(inUse).join("")}</div></aside>` : ""}</div>`;
}

/** The person has changed these files in the editor. */
const edited = ({ builds, release, drive }) => !!builds[`${release} ${drive}`]?.edited;

/** Makes the files again with these changes and no others. The finished ones stay until the new ones are ready. */
async function makeAgain(app, title, text, tries, then) {
  const { state } = app;
  if (!state.drive) return needDrive(app);
  if (!await askTable(app)) return;
  if (!await app.sheet({
    title,
    body: `${text}\n\nYou get a new folder. The old one stays.${edited(state) ? " What you have changed yourself in the editor is not in the new files." : ""}`,
    buttons: [{ label: "Cancel", value: false }, { label: "Make New Files", kind: "primary", value: true }],
    cancel: false,
  }) || !await askStart(app)) return;
  await then?.();
  Object.assign(state, { tries, making: true, wanted: { choice: app.choice(), tries } });
  app.sync();                           // not built any more, so the build page starts the job
  app.go("build");
}

const ids = (list) => list.map((t) => t.id);
const names = (list) => listing.format(list.map((t) => t.title));
const stay = (list) => (list.length ? ` ${names(list)} ${list.length === 1 ? "stays" : "stay"} in the files.` : "");

/** New files with this change. `then` runs right before the build begins. */
export async function makeFiles(app, id, then) {
  const { tries: all } = app.state.advice, change = all.find((t) => t.id === id), last = usedOf(app.state).at(-1);
  let keep = usedOf(app.state);
  // Changes that did not help must not pile up. The ones before the last were kept because they helped.
  if (last) {
    const helped = await app.sheet({
      title: "Did the last change help?",
      body: `${last.title} is in your files now. Keep it only if something works better with it. If you have not used these files yet, do that before you try another change.`,
      buttons: [{ label: "Cancel", value: null }, { label: "No, Leave It Out", value: false }, { label: "Yes, Keep It", value: true }],
    });
    if (helped === null) return;
    if (!helped) keep = keep.slice(0, -1);
  }
  const kept = keep.length ? `${stay(keep)} If the new change is for the same thing, it takes its place.` : "";
  await makeAgain(app, "Make new files with this change?", `${change.title}. ${change.body}${kept}`, [...ids(keep), id], then);
}

function remove(app, id) {
  const used = usedOf(app.state), gone = used.find((t) => t.id === id), keep = used.filter((t) => t !== gone);
  return makeAgain(app, "Make new files without this change?", `${gone.title} is left out.${stay(keep)}`, ids(keep));
}

const startFresh = (app) => makeAgain(app, "Make new files without these changes?", "The new files use the settings that Hackbook chose first.", []);

/** Only the files for this version and drive. They may be gone, or somebody has changed them. */
export async function showFiles(app) {
  const { pc, release, drive } = app.state;
  if (await core.showFiles(pc.id, release, drive) === "gone") await app.filesGone();
}

// ---------------------------------------------------------------- the page
const VIEW = { next, bios, tries };
const HEAD = {
  next: ["What to do next", "Your files are finished. macOS and the USB stick are still to come."],
  bios: ["Settings to change in the BIOS", "The BIOS is a PC's own settings screen. You need it when you start from the USB stick, not now."],
  tries: ["If macOS does not start, or a part does not work", "Let Hackbook read the log on the installer drive, or choose what you see and try one change at a time."],
};
/** The files have other USB ports than the person wants: `old_ports` of `lastFiles`. */
const OLD = {
  chosen: "The USB ports have changed since these files were made. Continue asks whether you want new ones.",
  doesNotFit: "Your USB ports have changed, so your own choice in these files does not fit any more. Continue asks what to do.",
};
/** Also for somebody who comes back with a finished stick. */
const headOf = (id, { state: { written, builds, release, drive }, isOld }) => (id !== "next" ? HEAD[id]
  : isOld() ? ["What to do next", OLD[builds[`${release} ${drive}`].old]]
  : written ? ["What to do next", "Your files are finished, and they are on your USB stick."]
  : builds[`${release} ${drive}`]?.here ? HEAD.next
  : ["What to do next", "Your files are finished. If you have made the USB stick already, open the Guide. If not, continue."]);
const STATUS = { next: "Nothing on this PC was changed.", bios: "Take a photo of each setting first. Off may be called Disabled, and On Enabled.", tries: "Each try makes a new folder with startup files." };

export const files = {
  id: "files",
  step: 2,
  cls: "guide files",
  title: "Your Startup Files",
  subtitle: ({ state }) => `macOS ${nameOf(state)} for ${state.pc.report.pc}`,
  status: (app) => STATUS[about(app)],
  tools: ["paper"],
  buttons: (app) => [
    { label: "Back", act: () => app.back() },
    ...(about(app) === "tries" && usedOf(app.state).length > 1 ? [{ label: "Start Fresh...", act: () => startFresh(app) }] : []),
    { label: "Edit...", act: () => editMade(app) },
    { label: "Show Files", act: () => showFiles(app) },
    { label: "Continue", kind: "primary", act: () => toStick(app) },
  ],
  view(app) {
    const now = about(app);
    const tabs = TABS.map(([id, label]) => `<button data-about="${id}" ${id === now ? 'aria-current="page"' : ""}>${label}</button>`);
    return `${heading(...headOf(now, app))}<div class="bar"><nav class="seg" aria-label="About your startup files">${tabs.join("")}</nav>${now === "tries" ? button("Find Out Why...", "", "data-find") : ""}</div>${VIEW[now](app.state.advice, app.state)}`;
  },
  mount(el, app) {
    // An agent can make new files at any time, and then the words above are not true any more.
    const lookAgain = () => { if (app.isOld()) app.newAdvice(); };
    lookAgain();
    addEventListener("focus", lookAgain);
    el.querySelector(".seg").addEventListener("click", (e) => {
      const to = e.target.closest("button")?.dataset.about;
      if (!to || to === about(app)) return;
      app.state.about = to;
      app.redraw();
      el.closest("#page")?.scrollTo(0, 0);
      app.say(headOf(to, app).join(". "));
    });
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-try], [data-remove], [data-more], [data-ports], [data-find]");
      if (!b) return;
      if (b.dataset.ports !== undefined) return void checkPorts(app).catch(app.fail);
      if (b.dataset.find !== undefined) return void findOut(app).catch(app.fail);
      const { more, try: wanted, remove: gone } = b.dataset;
      (more !== undefined ? readNotes(app, "Good to know about your files", app.state.advice.notes) : wanted ? makeFiles(app, wanted) : remove(app, gone)).catch(app.fail);
    });
    return () => removeEventListener("focus", lookAgain);
  },
};

// ---------------------------------------------------------------- on paper
export function printFiles({ state }) {
  const { next, notes, bios, tries } = state.advice;
  const list = (rows) => `<ul>${rows.map((r) => `<li><b>${esc(r.title)}${r.value ? `: ${esc(r.value)}` : ""}</b><br>${esc(r.detail ?? r.body)}</li>`).join("")}</ul>`;
  const part = (title, rows) => (rows.length ? `${title}${list(rows)}` : "");
  document.querySelector("#print").innerHTML = `
    <h1>Startup files for macOS ${esc(nameOf(state))} on ${esc(state.pc.report.pc)}</h1>
    ${part("<h2>What to do next</h2>", next)}
    ${part("<h2>Good to know</h2>", notes)}
    <h2>Settings to change in the BIOS</h2><p>You need them when you start from the USB stick. ${esc(bios.open)}</p>
    ${part("<p>Must change:</p>", bios.must)}${part("<p>Change if you see it:</p>", bios.check)}<p>Then:</p>${list([bios.save])}
    ${part("<h2>If macOS does not start, or a part does not work</h2><p>Hackbook can make the files again with one of these changes. Try one at a time, from top to bottom. To get back to them, open Hackbook on this PC and choose Check This PC, then Open Last Files, then the tab If it does not start.</p>",
      tries.map((t) => (t.used ? { title: `${t.title} (in your files now)`, body: `${t.purpose} ${t.body}` } : { title: t.symptom, body: `${t.symptom_text} ${t.title}: ${t.body}` })))}`;
  window.print();
}

/** After an update of Hackbook: new files are offered once, and only if this PC gains something. */
export async function askRenew(app) {
  const { last, pc, release, drive } = app.state;
  if (pc.demo || !last?.gains.length || last.release !== release || last.drive !== drive) return;
  const asked = `${last.id} ${last.now}`;
  try { if (localStorage.getItem("renew") === asked) return; } catch { /* then it is asked every time */ }
  const many = ["", "one thing", "two things", "three things", "four things"][last.gains.length];
  const again = await app.sheet({
    wide: true,
    title: "Build new startup files?",
    body: `You made yours ${last.made} with Hackbook ${last.app}. Version ${last.now} would do ${many} differently for this PC.`,
    html: `<div class="group what">${last.gains.map((g) => `<div class="row"><span class="tile">${icon(g.icon, 18)}</span>${words(g.title, g.text)}</div>`).join("")}</div><p class="kept">If everything works, you can keep what you have.</p>`,
    buttons: [{ label: "Keep Mine", value: false }, { label: "Build Again...", kind: "primary", value: true }],
    cancel: null,
  });
  if (again === null) return;
  try { localStorage.setItem("renew", asked); } catch { /* same here */ }
  if (again) await startBuild(app);
}

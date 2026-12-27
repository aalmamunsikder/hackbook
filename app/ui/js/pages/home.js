// "Your Hackintosh": the area for a PC that runs macOS already. The rows and their words come from desk/src/installed.rs.
// `state.mac` = macOS runs here, and `state.home` is the last look at it.
import * as core from "../core.js";
import { button, dot, esc, heading, icon, kindOf, note, single, tower, words } from "../parts.js";
import { tellButton } from "../tell.js";
import { ring } from "./after.js";
import { mayLook, openFiles, openRepair, withoutStick } from "./area.js";

const { home } = core;
/** The rows of the sidebar: page, name, sign. */
export const AREA = [["overview", "Overview", "done"], ["updates", "Updates", "download"], ["startup", "Startup", "power"], ["repairs", "Repairs", "hammer"], ["backups", "Backups", "undo"]];
const page = (more) => ({ step: -1, tools: [], subtitle: ({ state }) => state.home?.macos ?? "macOS", ...more });
const split = (left, right) => `<div class="split"><div class="stage">${left}</div><div class="side">${right}</div></div>`;
const ANSWER = { good: true, bad: false, open: null };
const BUTTON = { play: "Play a Sound", driver: "Bring Back...", look: "Look..." };

/** What only the person can say. Its row opens the question. */
const QUESTIONS = {
  account: { title: "Do messages arrive?", body: "Open Messages in macOS and send one to yourself. If you have not signed in yet, do that first.", no: "No, They Don't", yes: "Yes, They Do" },
  start: { title: "Does macOS start without the stick?", body: "Shut down, take out the stick and turn the PC on again. Keep the stick in a safe place.", no: "No, It Doesn't", yes: "Yes, It Does" },
};
const canAsk = (row) => !!QUESTIONS[row.id] && !row.act && (row.state === "open" || row.told);

const said = (row) => (row.state === "good" ? `<span class="answer">Works${dot("good")}</span>` : row.state === "bad" ? "" : `<span class="answer">${canAsk(row) ? "Not tried" : "Not sure"}</span>`);
function line(row, can) {
  const text = `<span class="tile">${icon(row.icon, 19)}</span>${words(row.title, row.detail, row.state === "bad" ? "care" : "")}`;
  if (canAsk(row)) return `<button class="row" data-ask="${row.id}">${text}${said(row)}${icon("next", 13, 2.2)}</button>`;
  if (row.act && can(row.act)) return `<div class="row">${text}${button(BUTTON[row.act], row.state === "bad" ? "primary" : "", `data-act="${row.act}" data-row="${row.id}" aria-label="${esc(row.title)}: ${BUTTON[row.act]}"`)}</div>`;
  return `<div class="row">${text}${said(row)}</div>`;
}
/** A button is only there if its page is. */
const can = () => () => true;

/** What the button of a row opens. */
function openRow(app, { id, told, state }) {
  if (id !== "start") return openRepair(app, id);
  // After a no only the person can say that it works now.
  return told && state === "bad" ? ask(app, id, [{ label: "How...", value: "how" }]) : withoutStick(app);
}

/** The first page in macOS. */
const hello = (view) => split(`${tower(0.62, true, kindOf(view))}<div class="caption"><b>This PC</b>It runs ${esc(view.macos)}</div>`,
  `${heading("Your hackintosh is running", "From now on, Hackbook helps you to keep it that way.")}
  <div class="group lines mine">${[["macOS", view.macos.replace("macOS ", "")], ...view.facts].map(([name, value]) => `<div class="row"><b>${esc(name)}</b><span class="value">${esc(value)}</span></div>`).join("")}</div>${mayLook()}`);
async function greet(app) {
  await home.greeted();
  app.state.home.first = false;
  app.redraw(true);
}

/** Looks at macOS once more. Takes a few seconds. */
export async function lookAgain(app) {
  app.state.home = await app.hold(home.look(), "Looking at your hackintosh...");
  app.state.area.tiles = null;
  if (app.onPage("overview")) app.redraw();
}

export const overview = page({
  id: "overview",
  area: "overview",
  title: "Overview",
  cls: "works",
  status: ({ state }) => (state.home?.first ? "Hackbook sends nothing about this PC to anybody." : state.home?.news) ?? "Hackbook only looks. It changes nothing, and it needs no password.",
  buttons: (app) => (app.state.home?.first ? [{ label: "Continue", act: () => greet(app) }] : app.state.home ? [tellButton(app), { label: "Check Again", act: () => lookAgain(app) }] : []),
  view(app) {
    const { home: view } = app.state;
    if (!view) return split(tower(0.62, true, "pc"), `${heading("Your hackintosh is running", "Hackbook looks at it now. That takes a few seconds.")}${note("shield", "Nothing leaves this PC", "Hackbook sends nothing about it to anybody.")}`);
    if (view.first) return hello(view);
    const checks = view.rows.map((row) => ({ answer: ANSWER[row.state] }));
    const picture = view.release ? ring({ release: view.release, name: view.name, checks }) : tower(0.62, true, kindOf(view));
    return split(`${picture}<div class="caption"><b>${esc(view.works)}</b>Checked just now</div>`,
      `${heading(view.title, view.text)}<div class="group checks">${view.rows.map((row) => line(row, can(app))).join("")}</div>`);
  },
  mount(el, app) {
    const go = single(async ({ ask: id, act, row }) => {
      if (id) return ask(app, id);
      if (act === "play") return listen(app);
      return openRow(app, app.state.home.rows.find((one) => one.id === row));
    });
    el.querySelector("[data-open-files]")?.addEventListener("click", () => look().catch(app.fail));
    const look = single(async () => { if (await openFiles(app, true)) await greet(app); });
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-ask], [data-act]");
      if (b) go(b.dataset).catch(app.fail);
    });
  },
});

async function tell(app, id, works) {
  app.state.home = await app.hold(home.tell(id, works));
  app.state.area.tiles = null;
  app.redraw();
}

async function ask(app, id, more = []) {
  const { title, body, no, yes } = QUESTIONS[id];
  const works = await app.sheet({
    title,
    body,
    wide: more.length > 0,
    buttons: [{ label: "Not Now", value: null }, ...more, { label: no, value: false }, { label: yes, kind: "primary", value: true }],
    cancel: null,
  });
  if (works === "how") return withoutStick(app);
  if (works !== null) await tell(app, id, works);
}

/** Hackbook plays its own little tune, and only the person can say if it was heard. */
async function listen(app) {
  let answer = "again";
  try {
    while (answer === "again") {
      const output = await home.play();
      answer = await app.sheet({
        wide: true,
        title: "Do you hear the music?",
        body: "It plays for some seconds. Turn the volume up if it is quiet.",
        html: `<div class="group music"><div class="row playing"><span class="tile big">${icon("sound", 20)}</span><div><b>${esc(output ?? "Sound")}</b><div class="meter"><i></i></div></div></div></div>`,
        buttons: [{ label: "Play Again", value: "again" }, { label: "No Sound", value: false }, { label: "Yes, I Do", kind: "primary", value: true }],
        cancel: null,
      });
    }
  } finally {
    home.quiet().catch(console.error);
  }
  if (answer !== null) await tell(app, "sound", answer);
}

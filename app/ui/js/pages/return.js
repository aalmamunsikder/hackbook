// After a start from the installer drive: did macOS start, why did it stop, and what helps. What is said here comes from
// desk/src/why. These pages also work before this PC was checked, so `state.pc` can be null.
// `state.from` is the last installer drive or null, `state.why` the start that is explained, `state.fixed` the last change.
// `state.reason` is like `state.why`, for a reason that the person has named. The question about the screen is in screen.js.
import * as core from "../core.js";
import { badge, button, caution, dot, esc, heading, icon, lines, note, single, usbStick, words } from "../parts.js";
import { connectAgent } from "../sheets.js";
import { openWorks } from "./after.js";
import { wayIn } from "./guide.js";

const { starts } = core;
// The drive can be another one than the last that Hackbook has made, so most pages don't name a macOS.
export const page = (more) => ({ step: 4, cls: "came", title: "Install", subtitle: "After a start from the installer drive", tools: [], ...more });
/** A row that is one big button. */
export const way = (id, glyph, title, text) => `<button class="row way" data-way="${id}"><span class="tile big">${icon(glyph, 20)}</span>${words(title, text)}${icon("next", 14, 2.2)}</button>`;
export const back = (app) => ({ label: "Back", act: () => app.backward() });
export const split = (left, right) => `<div class="split"><div class="stage">${left}</div><div class="side">${right}</div></div>`;

/** Where the person begins: with the question, or with the drive if Hackbook does not know of one. */
export const findOut = single(async (app) => {
  app.state.from ??= app.state.sample ? null : await starts.returning().catch(() => null);
  app.state.byHand = false;
  app.go(app.state.from && !app.state.pc ? "return" : "plug");
});

// ---------------------------------------------------------------- did macOS start?
/** The checked PC with its finished files, as after the USB stick. */
async function goOn(app, to) {
  const found = await app.resume();
  if (!found) return false;           // the person has closed a question about this PC
  if (found === "ready") return to();
  await app.sheet({
    title: "The guide is on the installer drive",
    body: "Hackbook can't find the startup files of this drive on this PC, so it can't show their guide here. Open START HERE.html on the drive, on any computer.",
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
}

/** OpenCore's log ends the same after a good start, so only the person can say it. */
export async function appeared(app) {
  const { state } = app;
  await starts.appeared();
  Object.assign(state.why, { ask: false, answer: null });
  Object.assign(state, { answer: null, shown: null });
  if (await app.sheet({
    title: "This start was good",
    body: "The startup files work on this PC, so change nothing. macOS restarts by itself a few times while it installs. The guide says what comes next.",
    buttons: [{ label: "Close", value: false }, { label: "Open the Guide", kind: "primary", value: true }],
    cancel: false,
  })) await goOn(app, () => app.toGuide());
}

const WAYS = {
  async yes(app) {
    await starts.macosRuns();
    const closed = await goOn(app, () => {
      app.state.runs = true;
      return openWorks(app);
    });
    if (closed !== false) app.state.from = null;       // the question is answered
  },
  async no(app) {
    app.state.byHand = false;
    app.go("plug");
  },
  later: (app) => goOn(app, () => app.toGuide()),
};

export const comeBack = page({
  id: "return",
  subtitle: ({ state: { from } }) => `macOS ${from.name} for ${from.pc}`,
  status: ({ state }) => `You made the installer drive ${state.from.made}.`,
  buttons: (app) => [{ label: "Start Over...", act: () => startOver(app) }],
  view: ({ state: { from } }) => split(
    `${badge(from.release, from.name)}<div class="caption"><b>macOS ${esc(from.name)}</b>Installer on ${esc(from.drive)}${from.size ? `, ${esc(from.size)}` : ""}</div>`,
    `${heading("Did macOS start?", "Welcome back. Tell Hackbook how it went.")}<div class="group ways">
      ${way("yes", "ran", "Yes, macOS is running", "See what works already, and repair what does not.")}
      ${way("no", "halted", "No, it stopped", "Hackbook reads the installer drive to find out why.")}
      ${way("later", "clock", "I haven't tried yet", "Go on with the guide where you left it.")}</div>`),
  mount(el, app) {
    const go = single((id) => WAYS[id](app));
    el.addEventListener("click", (e) => {
      const id = e.target.closest("[data-way]")?.dataset.way;
      if (id) go(id).catch(app.fail);
    });
  },
});

async function startOver(app) {
  if (!await app.sheet({
    title: "Start over?",
    body: `Hackbook then stops asking about ${app.state.from.drive}. The drive and your startup files stay as they are.`,
    buttons: [{ label: "Cancel", value: false }, { label: "Start Over", kind: "primary", value: true }],
    cancel: false,
  })) return;
  await starts.forget();
  app.state.from = null;
  await app.startOver();
}

// ---------------------------------------------------------------- the drive
/** The page with a setting of the BIOS has to know how this PC gets there. */
export const ready = (app, answer) => (answer?.card?.act === "bios" ? wayIn(app).then(() => answer, () => answer) : answer);

async function read(app, id) {
  const { state } = app, all = starts.why(id).then(async (why) => [why, await ready(app, why.answer)]);
  const [why, answer] = await app.hold(all, "Reading the drive...");
  Object.assign(state, { why, place: id, answer, reason: null, shown: answer && { seen: answer.seen, line: answer.line, type: false, step: null } });
}
/** `show` is `app.go` or `app.replace`. The person has answered the question about the screen before, so it goes on there.
 * If the PC was started from the drive since then, there is no answer yet, and the question comes again. */
function openWhy(app, show) {
  show("why");
  if (app.state.answer) app.go("answer");
}

/** `state.byHand`: the person has chosen one of several drives, so none is opened without a click. */
export const plug = page({
  id: "plug",
  status: "Hackbook only reads the drive now.",
  buttons: (app) => [back(app), { label: "Choose Folder...", act: () => choose(app) }],
  view: () => split(
    `${usbStick("graphite")}<div class="caption"><span class="spin"></span><b>Waiting for the drive</b>It appears here by itself.</div>`,
    `${heading("Plug in the installer drive", "OpenCore wrote on it what happened at the start.")}
      ${lines([{ title: "Take the drive that you started from", detail: "Only that one has the log." }, { title: "Plug it into this PC", detail: "Any USB socket will do." }], 1)}
      <div class="found"></div>${note("shield", "Nothing leaves this PC", "The file stays on the drive, and serial numbers are not shown.")}`),
  mount(el, app) {
    let here = true, busy = false, shown = "";
    const box = el.querySelector(".found");
    const open = async (id, byHand) => {
      if (busy) return;
      busy = true;
      try {
        await read(app, id);
        if (!here) return;
        app.state.byHand = byHand;
        // A single drive leads on by itself, so Back must not lead to it again.
        openWhy(app, byHand ? app.go : app.replace);
      } finally {
        busy = false;
      }
    };
    const show = ({ drives, one }) => {
      if (one && !app.state.byHand) return open(one, false);
      const next = JSON.stringify(drives);
      if (next === shown) return;
      shown = next;
      box.innerHTML = drives.length ? `<h3>${drives.length === 1 ? "Connected now" : "Which one is it?"}</h3><div class="group ways low">${drives.map((d) => way(d.id, d.detail.includes("outside") ? "usb" : "drive", d.name, d.detail)).join("")}</div>` : "";
      if (drives.length) app.say(`${drives.length} ${drives.length === 1 ? "drive" : "drives"} found.`);
    };
    box.addEventListener("click", (e) => {
      const id = e.target.closest("[data-way]")?.dataset.way;
      if (id) open(id, true).catch(app.fail);
    });
    (async () => {
      let next = starts.drives();
      while (here) {
        const found = await next;
        if (!here) return;
        try {
          await show(found);
        } catch (error) {                 // it was pulled out while Hackbook read it
          app.state.byHand = true;
          if (!here) return;
          await app.fail(error);
          shown = "";
          await show(await starts.drives());
        }
        if (here) next = starts.waitForDrive();
      }
    })().catch((error) => here && app.fail(error));
    return () => { here = false; };
  },
});

/** Some systems don't open a drive by themselves, or open it at a place that Hackbook does not know. */
async function choose(app) {
  const { state } = app, before = state.byHand;
  state.byHand = true;                // a drive that is plugged in now must not open its page over this one
  try {
    const id = await starts.chooseDrive();
    if (!id) return void (state.byHand = before);
    await read(app, id);
  } catch (error) {
    state.byHand = before;
    throw error;
  }
  openWhy(app, app.go);
}

// ---------------------------------------------------------------- why it stopped
const SURE = { certain: ["check", "Found in the log", "good"], likely: ["check", "Likely reason", "good"], possible: ["help", "Not certain", "care"] };
const GLYPH = { otherMemorySettings: "sliders", flipVirtualMap: "sliders", fewerMemoryChanges: "sliders", pciAddresses: "place", noProcessorInfo: "cpu", noIsolationTable: "layers" };

/** "today, 14:32". The time in a log comes from the clock of the PC. */
function when({ at, world }) {
  const date = new Date(at + (world ? "Z" : ""));
  if (Number.isNaN(date.getTime())) return "";
  const day = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((day(new Date()) - day(date)) / 864e5);
  const clock = date.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  return `${days === 0 ? "today" : days === 1 ? "yesterday" : date.toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" })}, ${clock}`;
}

/** The six stages of a start. The line grows to where it stopped. `open`: a good start ends there too, so it is no warning. */
export function journey({ way: { stages, reached, here, open }, time, drive }) {
  const stage = (label, i) => {
    const now = here && i === reached, past = i < reached;
    return `<li class="${past ? "past" : now ? `now ${open ? "open" : ""}` : ""}" style="--i:${i}" ${now ? 'aria-current="step"' : ""}>${past ? dot("good", true) : now && !open ? caution(22) : '<span class="ring"></span>'}<div><b>${esc(label)}</b>${now ? `<small>${esc(here)}</small>` : ""}</div></li>`;
  };
  const start = time && when(time);
  return `<div class="journey"><h3>How far it came</h3><ol>${stages.map(stage).join("")}</ol>
    <p>${start ? `Start of ${esc(start)}, from ${esc(drive)}` : `${esc(drive)} has no log of a start`}</p></div>`;
}

const line = (glyph, label, name, act) => `<div class="row">${icon(glyph, 18)}<span>${label}</span>${button(name, "", `data-act="${act}"`)}</div>`;
const more = (why) => `<div class="group more">${why.log ? line("log", "Read the log yourself", "Show Log", "log") : ""}${line("agent", "Ask Claude, ChatGPT or another agent", "Connect...", "agent")}</div>`;
/** With a likely reason nobody is asked about the screen, but the start can have gone well all the same. */
const goodCard = (w) => (w.good && !w.question ? `<div class="group more">${line("ran", "Did the installer or macOS appear?", "Yes, It Did", "good")}</div>` : "");
const repairCard = ({ title, text, get }) => `<div class="group mend"><span class="tile big">${icon(get ? "download" : "wrench", 20)}</span><div><b>${esc(title)}</b><p>${esc(text)}</p></div>${button("Repair...", "primary", 'data-change="repair"')}</div>`;
/** `main`: this is the main button of the page. */
const tryRow = (main) => ({ id, title, text }, i) => `<div class="row"><span class="tile">${icon(GLYPH[id], 18)}</span><div id="try-${id}"><b>${esc(title)}</b><small>${esc(text)}</small></div>${button("Try This...", main && !i ? "primary" : "", `data-change="${id}" aria-describedby="try-${id}"`)}</div>`;
/** The question, not about something that the person has done by hand. */
function askScreen(app) {
  if (app.state.shown) app.state.shown.step = null;
  app.go("shown");
}
const askCard = () => `<div class="group asks"><span class="tile big">${icon("camera", 20)}</span>${words("What did the screen show last?", "Your answer says more than the log.")}${button("Choose...", "primary", 'data-act="shown"')}</div>`;

/** The page for a start and its reason. `of`: where it is in the state. */
const reasonPage = (id, of) => page({
  id,
  status: (app) => (of(app).tries.length ? "Try one change at a time." : of(app).status),
  buttons(app) {
    const { kind, log, make_again: again, new_files: files, restart, good, question } = of(app);
    return [
      back(app),
      ...(good && question ? [{ label: "The Installer Appeared", act: () => appeared(app) }] : []),
      ...(kind === "tries" ? [...(log ? [{ label: "Show Log", act: () => showLog(app) }] : []), { label: "Connect an AI Agent...", act: () => connectAgent(app) }] : []),
      ...(kind === "notStarted" ? [{ label: "How to Restart...", kind: "primary", act: () => howToRestart(app, restart) }] : []),
      ...(again && app.canCheck() ? [{ label: files ? "Make New Files..." : "Make the Drive Again...", kind: "primary", act: () => makeAgain(app, files) }] : []),
    ];
  },
  view(app) {
    const w = of(app), [glyph, label, tone] = SURE[w.sure] ?? [];
    const rows = w.tries.length ? `<div class="group options">${w.tries.map(tryRow(!w.question)).join("")}</div>` : "";
    const body = w.kind === "notStarted" ? lines(w.steps, 1) + note("usb", "Try another USB socket", "Best one directly on the PC, at the back. Not a hub.")
      : w.kind === "tries" ? (w.question ? askCard() + (rows && `<h3 class="or">Or try a change right away</h3>${rows}`) : rows + note("camera", "A photo helps", "Take a picture of the last lines on the screen. They say more than the log, and you can show them to an AI agent.") + goodCard(w))
      : (w.question ? askCard() : "") + (w.repair ? repairCard(w.repair) : "") + goodCard(w) + more(w);
    return split(journey(w), `${label ? `<span class="pill ${tone}">${icon(glyph, 13, 2.6)}${label}</span>` : ""}${heading(w.title, w.text)}
      ${w.compared ? `<p class="compared">${icon("again", 16)}${esc(w.compared)}</p>` : ""}${body}`);
  },
  mount(el, app) {
    const act = single(async ({ change, act: what }) => (change ? tryOut(app, change, of(app).repair) : what === "shown" ? askScreen(app) : what === "log" ? showLog(app) : what === "good" ? appeared(app) : connectAgent(app)));
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-change], [data-act]");
      if (b) act(b.dataset).catch(app.fail);
    });
  },
});
export const why = reasonPage("why", ({ state }) => state.why);
export const reason = reasonPage("reason", ({ state }) => state.reason);

export async function showLog(app) {
  const { title, lines: list, from_top: top } = await starts.log();
  await app.sheet({
    role: "dialog",
    wide: true,
    title,
    body: `${top ? "The reason is at the top. The names of drivers at the end say nothing about it." : "The last lines are at the bottom."} Serial numbers are taken out. The whole file is on the drive.`,
    html: `<div class="log" tabindex="0" role="log" aria-label="${esc(title)}">${list.map((l) => `<p><i>${l.number}</i><span>${esc(l.text)}</span></p>`).join("")}</div>`,
    buttons: [{ label: "Done", kind: "primary", value: null }],
    mount(el) {
      const box = el.querySelector(".log");
      if (!top) box.scrollTop = box.scrollHeight;
    },
  });
}

/** Works out what the change would do. It can need a download, which can be stopped. Null after a stop. */
async function planned(app, change, download, helped) {
  if (!download) return app.hold(starts.plan(change, helped), "Looking at the files...");
  let failed = null, plan = null, ended = false, job = null;
  await app.sheet({
    title: "Getting what is missing",
    body: "This takes a few seconds. Hackbook checks every file after the download.",
    html: '<div class="meter wait"><i></i></div>',
    buttons: [{ label: "Stop", value: null }],
    mount(el, close) {
      job = starts.plan(change, helped).then((found) => { plan = found; }, (error) => { failed = error; }).then(() => { ended = true; close(null); });
    },
  });
  // Stop, or the Escape key. Nothing else can begin until the download has really ended.
  if (!ended) {
    const stop = () => starts.stopPlan().catch(console.error);
    const again = setInterval(stop, 250);
    stop();
    await app.hold(job, "Stopping...").finally(() => clearInterval(again));
    return null;
  }
  if (failed && !failed.stopped) throw failed;
  return failed ? null : plan;
}

/** True or false, or null if the person closes the question. */
export const didItHelp = (app) => app.sheet({
  title: "Did macOS come further than before?",
  body: "Think of the last lines on the screen after your last change. If they were the same, the next change takes its place. If there were more, both stay.",
  buttons: [{ label: "Cancel", value: null }, { label: "Yes, Further", value: true }, { label: "No, the Same", kind: "primary", value: false }],
  cancel: null,
});

/** `about` says if something is downloaded: {get}, or {card: {get}} of an answer. */
export async function tryOut(app, change, about) {
  const { state } = app, repair = change === "repair", undone = change === "back";
  let helped = false;
  if (state.why.ask && !repair) {
    helped = await didItHelp(app);
    if (helped === null) return;
  }
  const plan = await planned(app, change, !!(about?.card ?? (repair ? about : null))?.get, helped);
  if (!plan) return;
  const row = ({ title, detail }) => `<div class="row">${icon("check", 16, 2.4)}${words(title, detail)}</div>`;
  if (!await app.sheet({
    title: plan.title,
    body: plan.body,
    html: `<div class="group changes" tabindex="0">${plan.changes.map(row).join("")}${row({ title: "The version from before is kept", detail: "You can go back to it at any time." })}</div>`,
    buttons: [{ label: "Cancel", value: false }, { label: repair ? "Repair" : undone ? "Take It Back" : "Try This", kind: "primary", value: true }],
    cancel: false,
  })) return;
  const done = await app.hold(starts.change(), "Changing the files on the drive...");
  if (undone) {                         // no new start is needed, so the next change comes at once
    state.answer = await app.hold(starts.answer().then((answer) => ready(app, answer)), "Looking for the next step...");
    return app.replace("answer");
  }
  state.fixed = { ...done, repair };
  Object.assign(state, { why: null, answer: null, reason: null, shown: null });
  app.replace("again");
}

/** Back to a checked PC with its files, and from there to a new drive. */
async function makeAgain(app, files) {
  const found = await app.resume();
  if (found === "ready") {
    app.noDrive(files);
    return files ? app.go("choose") : app.toStick();
  }
  if (found) await app.sheet({
    title: "Make the startup files first",
    body: "The files for this drive are not on this PC any more. Continue here, and then make the installer drive again.",
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
}

export const howToRestart = (app, body) => app.sheet({
  title: "Restart when you are ready",
  body,
  buttons: [{ label: "Done", kind: "primary", value: null }],
});

// ---------------------------------------------------------------- after a change
export const again = page({
  id: "again",
  status: "Hackbook remembers this try.",
  buttons(app) {
    const { undo, repair, restart } = app.state.fixed;
    return [
      ...(undo ? [{ label: repair ? "Undo Repair..." : "Undo Change...", act: () => undoIt(app) }] : []),
      { label: "How to Restart...", kind: "primary", act: () => howToRestart(app, restart) },
    ];
  },
  view: ({ state: { fixed } }) => split(
    `${usbStick("graphite")}<div class="caption">${dot("good", true)}<b>${esc(fixed.drive)}</b>Checked after writing</div>`,
    `${heading(fixed.title, fixed.body)}${lines(fixed.steps, 1)}${note("again", fixed.note.title, fixed.note.detail)}`),
});

async function undoIt(app) {
  const { state } = app, { drive } = state.fixed;
  if (!await app.sheet({
    title: "Go back to the files from before?",
    body: `The change on ${drive} is taken back. macOS then stops at the same place as before.`,
    buttons: [{ label: "Cancel", value: false }, { label: "Go Back", kind: "primary", value: true }],
    cancel: false,
  })) return;
  await app.hold(starts.undo(), "Putting the files back...");
  let failed = null;
  await read(app, state.place).catch((error) => { failed = error; });      // it was pulled out right after that
  if (failed) app.replace("plug");
  else openWhy(app, app.replace);
  state.fixed = null;
  if (failed) throw failed;
}

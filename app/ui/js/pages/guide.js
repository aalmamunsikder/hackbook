// The install guide: three pages under one step, and the printed version.
import * as core from "../core.js";
import { openWorks } from "./after.js";
import { findOut } from "./return.js";
import { button, caution, dot, esc, heading, icon, lines, note, single, words } from "../parts.js";

const PAGES = [["settings", "Settings"], ["install", "Install"], ["after", "Afterwards"]];
const COUNT = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten"];

// ---------------------------------------------------------------- the data
/** The version and drive to write about. Someone who only reads may not have chosen yet. */
function subject({ state: { pc, release, drive } }) {
  const choice = pc.choices.find((c) => c.id === release) ?? pc.choices.find((c) => c.recommended) ?? pc.choices[0];
  return { report: pc.report, choice, drive: drive ?? pc.drive ?? pc.report.drives[0].id };
}
const cache = new WeakMap();   // what the guide depends on -> {"sequoia crucial true": guide}
/** All of macOS is on the stick, or null if no stick was made since the start. Then the core knows it. */
const whole = ({ state }) => state.made[`${state.release} ${state.drive}`]?.whole ?? null;
/** The guide of a real PC depends on its finished files. New files get a new guide. */
const source = ({ state }) => (state.pc.demo ? state.pc.report : state.builds[`${state.release} ${state.drive}`]);
export const known = (app) => {
  const { choice, drive } = subject(app);
  return cache.get(source(app))?.[`${choice.id} ${drive} ${whole(app)}`];
};
/** `again`: also if it is known, because that reads the finished files of a real PC once more. */
export async function load(app, again = false) {
  const { choice, drive } = subject(app), from = source(app);
  const guide = (!again && known(app)) || await core.guide(app.state.pc.id, choice.id, drive, whole(app));
  // It is only for the button that restarts the PC. Without it the keys are there, and the files are not to blame.
  if (real(app)) await wayIn(app).catch(() => Object.assign(app.state.bios, { open: { possible: false, way: guide.way }, of: app.state.pc.id }));
  if (from) cache.set(from, { ...cache.get(from), [`${choice.id} ${drive} ${whole(app)}`]: guide });
  return guide;
}

// ---------------------------------------------------------------- pieces
const real = ({ state }) => !state.pc.demo;
const steps = (lines, low = "", from = 1) => `<div class="group steps ${low}" role="list">${lines.map((l, i) => `<div class="row" role="listitem"><span class="num">${from + i}</span><div><b>${esc(l.title)}</b><small>${esc(l.detail)}</small></div>${l.value ? `<span class="value">${esc(l.value)}</span>` : ""}</div>`).join("")}</div>`;

/** A fixed pattern that only looks like a code. It can't be scanned. */
function sampleCode() {
  let seed = 27, d = "";
  const chance = () => (seed = seed * 16807 % 2147483647) / 2147483647;
  const corner = (x, y) => (x < 8 && y < 8) || (x > 12 && y < 8) || (x < 8 && y > 12);
  for (let y = 0; y < 21; y++) for (let x = 0; x < 21; x++) if (!corner(x, y) && chance() < 0.5) d += `M${x} ${y}h1v1h-1z`;
  const eyes = [[0, 0], [14, 0], [0, 14]].map(([x, y]) => `<rect x="${x + 0.5}" y="${y + 0.5}" width="6" height="6" rx=".9" fill="none" stroke="#1d1d1f"/><rect x="${x + 2}" y="${y + 2}" width="3" height="3" rx=".65" fill="#1d1d1f"/>`);
  return `<svg viewBox="0 0 21 21" role="img" aria-label="Sample code for this demo"><path d="${d}" fill="#1d1d1f" shape-rendering="crispEdges"/>${eyes.join("")}</svg>`;
}
/** The steps of a real PC have more to say, so one is open at a time. All of them are on paper and on the stick. */
const opening = (list) => `<div class="group fold numbered">${list.map((l, i) => `<details name="steps" ${i ? "" : "open"}><summary><span class="num">${i + 1}</span>${esc(l.title)}</summary><p>${esc(l.detail)}</p></details>`).join("")}</div>`;

const onStick = (app) => `<div class="group phone"><b>Keep this guide at hand</b><p>${app.state.reading ? "You can't see this window while you install." : "This window closes when the PC restarts."} The same guide is in START HERE.html on the USB stick. Open it on another computer or phone, or print it.</p>${button("Print the Guide...", "", "data-print")}</div>`;
const phone = () => `<div class="group phone"><b>Open the guide on your phone</b><p>This window closes when the PC restarts.<br>Sample code for this demo.</p><div class="code">${sampleCode()}</div>${button("Print the Guide...", "", "data-print")}</div>`;

const drives = (g) => `<div class="group only">${caution()}<b>Erase only this drive</b><div><b>${esc(g.target)}</b>${g.keep.length ? `<hr><small>Do not erase</small>${g.keep.map((k) => `<b>${esc(k.title)}</b><small>${esc(k.detail)}</small>`).join("")}` : ""}</div></div>`;

// ---------------------------------------------------------------- the BIOS of a real PC
/** How this PC gets into its BIOS: see `bios.way` in core.js. It also works before a check. */
export async function wayIn({ state: { pc, bios } }) {
  const of = pc?.id ?? null;
  if (!bios.open || bios.of !== of) Object.assign(bios, { open: await core.bios.way(of), of });
  return bios.open;
}
const caps = ({ keys: [first, second] }, title = "") => `<div class="caps">${title && `<b>${title}</b>`}<kbd>${esc(first)}</kbd>or<kbd>${esc(second)}</kbd></div>`;
/** The card with the keys, for a PC that Hackbook can't restart into the BIOS. */
export const keysCard = ({ state: { bios, opened } }) => `<div class="group into"><b>Open the BIOS with a key</b><p>${opened
  ? "Hackbook can only restart the PC it runs on. Use one of these keys on the other one:"
  : bios.refused
  ? "This PC did not let Hackbook restart it into the BIOS. Nothing was changed. Use one of these keys instead:"
  : "Hackbook can't restart this PC into the BIOS. Use one of these keys:"}</p>${caps(bios.open.way)}<p>${esc(bios.open.way.how)}</p></div>`;
/** Hackbook can restart this PC, as far as anybody knows. Only after `wayIn`. */
export const canRestart = ({ state: { bios } }) => !!bios.open?.possible && !bios.refused;

/** "Turn on Above 4G Decoding", inside a sentence. */
const inside = (title) => title[0].toLowerCase() + title.slice(1);
/** Asks, and then restarts this PC into the BIOS. `one`: the only setting to change, {title, on: "USB stick"}, and
 * without it the person has the guide of this PC open. False: the PC has refused, and the page shows the keys from now on.
 * Null: the person does not want to, or has not allowed it. */
export const intoBios = single(async (app, one = null) => {
  const { state: { bios } } = app, open = await wayIn(app);
  let answer = "print";
  while (answer === "print") {
    answer = await app.sheet({
      title: "Restart into the BIOS?",
      body: "Save your work first. Your PC restarts now and opens its settings.",
      html: `<p class="then">This window closes. ${one
        ? `In the BIOS, ${esc(inside(one.title))}, save, and start from the ${one.on}. Take a photo of this first. Open Hackbook again if macOS stops.`
        : `Take a photo of the settings list with your phone, or print the guide. ${known(app)?.way?.direct ? `Your usual system may not start with these settings, so start from the stick right afterwards. ${esc(known(app).way.start)}` : "Open Hackbook again afterwards."}`}${open.asks ? ` ${esc(open.asks)}` : ""}</p>${open.key ? `<div class="group lines tell"><div class="row"><span class="sign">${icon("lock", 18, 1.8)}</span>${words(open.key.title, open.key.detail)}</div></div>` : ""}`,
      buttons: [...(one ? [] : [{ label: "Print the Guide...", kind: "apart", value: "print" }]), { label: "Not Now", value: null }, { label: "Restart", kind: "primary", value: "restart" }],
    });
    if (answer === "print") await app.printGuide();
  }
  if (!answer) return null;
  const went = await app.hold(core.bios.restart(one ? "answer" : "guide"), "Restarting...");
  if (went === "notAllowed") {
    await app.sheet({ title: "Your PC was not restarted", body: "Nothing was changed. The restart needs your permission.", buttons: [{ label: "OK", kind: "primary", value: null }] });
    return null;
  }
  if (went === "refused") {
    bios.refused = true;
    app.say("This PC did not let Hackbook restart it. Nothing was changed.");
    return false;
  }
  // The system closes this window. If another program stops the restart, the page is there again.
  await app.hold(new Promise((done) => setTimeout(done, 30000)), "Restarting...");
  return true;
});

/** "on" or "off": what Hackbook sees of Secure Boot after the person was in the BIOS. "first" before that, for another PC,
 * and if nobody can tell. */
const seen = ({ state: { bios, opened } }, { way }) => (opened || !bios.restarted || way.secure_boot === null ? "first" : way.secure_boot ? "on" : "off");
const part = (title, rows, from) => (rows.length ? `<h3>${title}</h3>${lines(rows, from)}` : "");
const card = (sign, title, detail, cls = "") => `<div class="group lines ${cls}"><div class="row"><span class="sign">${sign}</span>${words(title, detail)}</div></div>`;
const troubles = (g) => (g.trouble.length ? `<p>Look at these too if the PC does not start. If they don't help, change them back.</p>${lines(g.trouble, 1)}` : "");
const fold = (title, inside) => (inside ? `<div class="group fold trouble"><details><summary>${title}</summary>${inside}</details></div>` : "");

/** The list of settings, or the steps to the one that is still wrong. */
function biosList(g, app) {
  const { way, must, good, save } = g, at = seen(app, g), snap = `<p class="snap">${icon("camera", 18, 1.8)}${esc(way.photo)}</p>`;
  if (at === "on") {
    const rest = [...must.filter((l) => l.title !== "Secure Boot"), ...good];
    return `${card(caution(20), "Secure Boot is still on", "It still blocks your stick. Often the change was not saved.", "now")}
      <h3>Where the switch is</h3>${lines(way.switch, 1)}${card(icon("lock", 18, 1.8), way.gray.title, way.gray.detail)}
      ${fold("The other settings", (rest.length ? lines(rest, 1) : "") + troubles(g))}`;
  }
  const off = at === "off" ? card(dot("good", true), "Secure Boot is off now", "It no longer blocks your stick. Hackbook can't see the other settings, so compare them with this list.", "now") : "";
  return `${off}${snap}${part("Must change", must, 1)}${part("Change if you see it", good, must.length + 1)}${lines([off ? save : way.save], must.length + good.length + 1)}${fold("If the PC does not start", troubles(g))}`;
}

function biosCards(g, app) {
  const at = seen(app, g);
  const open = canRestart(app) ? `<div class="group into"><b>Open the BIOS${at === "first" ? "" : " again"}</b><p>Hackbook can restart this PC right into it.</p>${button("Restart into the BIOS...", at === "off" ? "" : "primary", "data-bios")}<hr>${caps(g.way, "Or with a key")}<p>${esc(g.way.how)}</p></div>` : keysCard(app);
  return `${open}<div class="group into"><b>Keep this guide at hand</b><p>Take a photo of this page, or print it. START&nbsp;HERE.html on the stick has it too.</p>${button("Print the Guide...", "", "data-print")}</div>`;
}

/** Only what was really seen. */
function biosStatus(app) {
  const g = known(app);
  if (!real(app)) return "Take a photo of each setting before you change it.";
  if (!g) return "";
  if (seen(app, g) !== "first") return "Hackbook looked again after the restart.";
  const { secure_boot: on } = g.way;
  return on === null ? "Nothing changes before you save in the BIOS." : `Hackbook looked during the check. Secure Boot is ${on ? "on" : "off"}.`;
}

/** The PC has restarted since the person was sent into the BIOS, and there is a stick to start from. */
const cameBack = ({ state }) => !state.reading && !state.opened && state.bios.restarted && !!state.from;

// ---------------------------------------------------------------- pages
function page({ id, head, sentence, status, last, main, aside, quiet }) {
  const at = PAGES.findIndex(([p]) => p === id);
  const cols = (g, app) => `<div>${main(g, app)}</div><aside>${aside(g, app)}</aside>`;
  return {
    id, step: 4, cls: "guide", status,
    title: ({ state }) => (state.reading ? "Guide" : "Install"),
    subtitle: (app) => (app.state.reading ? `macOS ${subject(app).choice.name} for ${app.state.pc.report.pc}` : app.state.runs ? "macOS is running" : "Your USB stick is ready"),
    tools: ({ state }) => (state.reading ? ["print"] : ["share", "print"]),
    buttons: (app) => [
      { label: "Back", act: () => app.back() },
      // Many people start from the stick right after the BIOS, and then they are here again because macOS stopped.
      ...(cameBack(app) ? [{ label: "macOS Stopped...", act: () => findOut(app) }] : []),
      last ? last(app) : { label: "Continue", kind: quiet?.(app) ? "" : "primary", act: () => app.go(PAGES[at + 1][0]) },
    ],
    view(app) {
      const g = known(app);
      const tabs = PAGES.map(([p, label], i) => `<button data-page="${p}" ${i === at ? `aria-current="page"` : ""}>${i + 1}&nbsp; ${label}</button>`);
      return `${heading(head, sentence(g, app))}<nav class="seg" aria-label="Pages of the guide">${tabs.join("")}</nav><div class="cols">${g ? cols(g, app) : ""}</div>`;
    },
    mount(el, app) {
      const box = el.querySelector(".cols"), line = el.querySelector(".head p");
      let here = true;
      el.querySelector(".seg").addEventListener("click", (e) => {
        const to = e.target.closest("button")?.dataset.page;
        if (to && to !== id) app.go(to);
      });
      box.addEventListener("click", (e) => {
        if (e.target.closest("[data-print]")) app.printGuide();
        if (e.target.closest("[data-bios]")) intoBios(app).then((goes) => here && goes === false && app.redraw(true)).catch(app.fail);
      });
      if (!known(app)) load(app).then((g) => {
        if (!here) return;
        box.innerHTML = cols(g, app);
        line.textContent = sentence(g, app);
        app.refresh();
      }).catch((error) => here && (real(app) ? app.filesGone() : app.fail(error)));
      return () => { here = false; };
    },
  };
}

export const settings = page({
  id: "settings",
  head: "Change these settings in the BIOS",
  sentence: (g, app) => `The BIOS is a PC's own settings screen. It opens before ${real(app) ? "your system" : "Windows"} starts.`,
  status: biosStatus,
  // The blue button is in the card, until nothing blocks the stick any more.
  quiet: (app) => real(app) && !(known(app) && seen(app, known(app)) === "off"),
  main(g, app) {
    if (real(app)) return biosList(g, app);
    const n = g.must.length + g.good.length, low = n > 3 ? "low tight" : "low";
    return `<h3>Must change</h3>${steps(g.must, low)}<h3>Change if you see it</h3>${steps(g.good, low, g.must.length + 1)}${steps([g.save], low, n + 1)}${note("about", "If the BIOS does not open by itself", g.bios)}`;
  },
  aside: (g, app) => (real(app) ? biosCards(g, app) : phone()),
});

export const install = page({
  id: "install",
  head: "Install macOS",
  sentence: (g, app) => (real(app) ? "Read all steps now, one after the other. You can't see this window while you install." : "Read this now. The same steps are in the guide on your phone."),
  status: "Allow several hours. The screen can stay dark for a while.",
  main: (g, app) => (real(app) ? opening(g.install) : steps(g.install, "six")),
  aside: (g) => drives(g) + note("again", "If something goes wrong", g.undo),
});

export const after = page({
  id: "after",
  head: "After macOS is installed",
  sentence: (g) => (g ? `${COUNT[g.after.length] ?? g.after.length} things to remember once you see the desktop.` : "Things to remember once you see the desktop."),
  status: ({ state }) => (state.reading || state.runs ? "You can open this guide again at any time." : state.opened ? "Take the stick and the guide to that PC." : "Save your work before you restart."),
  last: (app) => (app.state.reading
    ? { label: "Done", kind: "primary", act: () => app.doneReading() }
    : app.state.runs ? { label: "Continue", kind: "primary", act: () => openWorks(app) }
    : app.state.opened ? { label: "Print the Guide...", kind: "primary", act: () => app.printGuide() }
    : real(app) ? { label: "How to Restart...", kind: "primary", act: () => byHand(app) }
    : { label: "Restart into the BIOS...", kind: "primary", act: () => restart(app) }),
  main: (g, app) => (real(app) ? lines(g.after, 1) : steps(g.after)),
  aside: (g, app) => (real(app) ? onStick(app) : phone()),
});

/** With the stick, the person restarts by hand, because the start-up list opens only with its key. */
async function byHand(app) {
  const g = await load(app);
  if (await app.sheet({
    title: "Restart when you are ready",
    body: `Save your work and leave the USB stick plugged in. Then restart this PC. ${seen(app, g) === "off" || !(g.must.length || g.good.length) ? g.way.start : g.bios}\n\nFollow the guide from there. It is in START HERE.html on the stick, for another computer or your phone, or on paper.`,
    buttons: [{ label: "Print the Guide...", value: true }, { label: "Done", kind: "primary", value: false }],
    cancel: false,
  })) await app.printGuide();
}

async function restart(app) {
  const yes = await app.sheet({
    title: "Restart into the BIOS?",
    body: "Save your work first. Your PC will restart and open its settings screen.",
    buttons: [{ label: "Not Now", value: false }, { label: "Restart", kind: "primary", value: true }],
  });
  if (!yes) return;
  const again = await app.sheet({
    icon: true,
    title: "This is where the demo ends",
    body: "The finished app would restart your PC now. Nothing on this PC was changed.",
    buttons: [{ label: "Close", value: false }, { label: "Start Again", kind: "primary", value: true }],
  });
  if (again) await app.startOver();
}

// ---------------------------------------------------------------- on paper
export async function printGuide(app) {
  try {
    const g = await load(app), { report, choice } = subject(app);
    const list = (lines, from = 1) => `<ol start="${from}">${lines.map((l) => `<li><b>${esc(l.title)}${l.value ? `: ${esc(l.value)}` : ""}</b><br>${esc(l.detail).replaceAll("\n", "<br>")}</li>`).join("")}</ol>`;
    document.querySelector("#print").innerHTML = `
      <h1>Install macOS ${esc(choice.name)} on ${esc(report.pc)}</h1>
      <div class="box"><b>Erase only this drive: ${esc(g.target)}</b>${g.keep.map((k) => `<br>Do not erase ${esc(k.title)}. ${esc(k.detail)}`).join("")}</div>
      <h2>1. Settings to change in the BIOS</h2>
      <p>If the BIOS does not open by itself: ${esc(g.bios)} ${esc(g.way?.photo ?? "Take a photo of each setting before you change it.")}</p>
      ${real(app) && g.key ? `<p><b>${esc(g.key.title)}</b><br>${esc(g.key.detail)}</p>` : ""}
      ${g.must.length ? list(g.must) : ""}${g.good.length ? `<p>Change this only if you see it:</p>${list(g.good, g.must.length + 1)}` : ""}<p>Then:</p>${list([g.save], g.must.length + g.good.length + 1)}${g.way ? `<p>${esc(g.way.started)}</p>` : ""}
      ${g.trouble?.length ? `<p>If the PC does not start, look at these too. If they don't help, change them back:</p>${list(g.trouble)}` : ""}
      <h2>2. Install macOS</h2>
      <p>Allow several hours, more if your internet is slow. The screen can stay dark for a while.</p>${list(g.install)}
      <h2>3. After macOS is installed</h2>${list(g.after)}
      <h2>If something goes wrong</h2><p>${esc(g.undo)}</p>`;
    window.print();
  } catch (error) {
    if (real(app)) await app.filesGone();
    else app.fail(error);
  }
}

// The install guide: three pages under one step, and the printed version.
import * as core from "../core.js";
import { openWorks } from "./after.js";
import { button, caution, esc, heading, lines, note } from "../parts.js";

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

// ---------------------------------------------------------------- pages
function page({ id, head, sentence, status, last, main, aside }) {
  const at = PAGES.findIndex(([p]) => p === id);
  const cols = (g, app) => `<div>${main(g, app)}</div><aside>${aside(g, app)}</aside>`;
  return {
    id, step: 4, cls: "guide", status,
    title: ({ state }) => (state.reading ? "Guide" : "Install"),
    subtitle: (app) => (app.state.reading ? `macOS ${subject(app).choice.name} for ${app.state.pc.report.pc}` : app.state.runs ? "macOS is running" : "Your USB stick is ready"),
    tools: ({ state }) => (state.reading ? ["print"] : ["share", "print"]),
    buttons: (app) => [
      { label: "Back", act: () => app.back() },
      last ? last(app) : { label: "Continue", kind: "primary", act: () => app.go(PAGES[at + 1][0]) },
    ],
    view(app) {
      const g = known(app);
      const tabs = PAGES.map(([p, label], i) => `<button data-page="${p}" ${i === at ? `aria-current="page"` : ""}>${i + 1}&nbsp; ${label}</button>`);
      return `${heading(head, sentence(g, app))}<nav class="seg" aria-label="Pages of the guide">${tabs.join("")}</nav><div class="cols">${g ? cols(g, app) : ""}</div>`;
    },
    mount(el, app) {
      const box = el.querySelector(".cols"), words = el.querySelector(".head p");
      let here = true;
      el.querySelector(".seg").addEventListener("click", (e) => {
        const to = e.target.closest("button")?.dataset.page;
        if (to && to !== id) app.go(to);
      });
      box.addEventListener("click", (e) => { if (e.target.closest("[data-print]")) app.printGuide(); });
      if (!known(app)) load(app).then((g) => {
        if (!here) return;
        box.innerHTML = cols(g, app);
        words.textContent = sentence(g, app);
      }).catch((error) => here && (real(app) ? app.filesGone() : app.fail(error)));
      return () => { here = false; };
    },
  };
}

export const settings = page({
  id: "settings",
  head: "Change these settings in the BIOS",
  sentence: (g, app) => `The BIOS is a PC's own settings screen. It opens before ${real(app) ? "your system" : "Windows"} starts.`,
  status: "Take a photo of each setting before you change it.",
  main(g, app) {
    if (real(app)) {
      const part = (title, rows, from) => (rows.length ? `<h3>${title}</h3>${lines(rows, from)}` : "");
      return `${part("Must change", g.must, 1)}${part("Change if you see it", g.good, g.must.length + 1)}${lines([g.save], g.must.length + g.good.length + 1)}`;
    }
    const n = g.must.length + g.good.length, low = n > 3 ? "low tight" : "low";
    return `<h3>Must change</h3>${steps(g.must, low)}<h3>Change if you see it</h3>${steps(g.good, low, g.must.length + 1)}${steps([g.save], low, n + 1)}${note("about", "If the BIOS does not open by itself", g.bios)}`;
  },
  aside: (g, app) => (real(app) ? note("about", "How to open the BIOS", `Restart the PC. ${g.bios}`) + onStick(app) : phone()),
});

export const install = page({
  id: "install",
  head: "Install macOS",
  sentence: (g, app) => (real(app) ? "Read all steps now, one after the other. You can't see this window while you install." : "Read this now. The same steps are in the guide on your phone."),
  status: "Allow an hour or more. The screen can stay dark for a while.",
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

/** Hackbook does not restart a real PC. It says how the person does it. */
async function byHand(app) {
  const g = await load(app);
  if (await app.sheet({
    title: "Restart when you are ready",
    body: `Save your work and leave the USB stick plugged in. Then restart this PC. ${g.bios}\n\nFollow the guide from there. It is in START HERE.html on the stick, for another computer or your phone, or on paper.`,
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
    const list = (lines, from = 1) => `<ol start="${from}">${lines.map((l) => `<li><b>${esc(l.title)}${l.value ? `: ${esc(l.value)}` : ""}</b><br>${esc(l.detail)}</li>`).join("")}</ol>`;
    document.querySelector("#print").innerHTML = `
      <h1>Install macOS ${esc(choice.name)} on ${esc(report.pc)}</h1>
      <div class="box"><b>Erase only this drive: ${esc(g.target)}</b>${g.keep.map((k) => `<br>Do not erase ${esc(k.title)}. ${esc(k.detail)}`).join("")}</div>
      <h2>1. Settings to change in the BIOS</h2>
      <p>If the BIOS does not open by itself: ${esc(g.bios)} Take a photo of each setting before you change it.</p>
      ${real(app) && g.key ? `<p><b>${esc(g.key.title)}</b><br>${esc(g.key.detail)}</p>` : ""}
      ${g.must.length ? list(g.must) : ""}${g.good.length ? `<p>Change this only if you see it:</p>${list(g.good, g.must.length + 1)}` : ""}<p>Then:</p>${list([g.save], g.must.length + g.good.length + 1)}
      <h2>2. Install macOS</h2>
      <p>Allow an hour or more. The screen can stay dark for a while.</p>${list(g.install)}
      <h2>3. After macOS is installed</h2>${list(g.after)}
      <h2>If something goes wrong</h2><p>${esc(g.undo)}</p>`;
    window.print();
  } catch (error) {
    if (real(app)) await app.filesGone();
    else app.fail(error);
  }
}

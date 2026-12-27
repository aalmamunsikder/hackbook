// "After Installing": what works in macOS. The person tries one part after the other there, and says here how it went.
// What does not work leads to the page with what helps. The questions and every word about a fix come from
// core/src/after.rs. `state.works` is the list, {choice, view}, and `state.fix` what helps with one part.
import * as core from "../core.js";
import { badge, button, caution, dot, esc, heading, icon, kindOf, lines, listing, mark, note, single, tower, usbStick, words } from "../parts.js";
import { finished, tellButton } from "../tell.js";
import { askRenew, makeFiles } from "./files.js";
import { checkPorts } from "./ports.js";

const { starts } = core;
const page = (more) => ({ step: 5, title: "After Installing", tools: [], ...more });
const split = (left, right) => `<div class="split"><div class="stage">${left}</div><div class="side">${right}</div></div>`;
const viewOf = ({ state }) => state.works?.view;
const where = ({ state }) => [state.pc.id, state.release, state.drive];
const forWhom = (app) => `macOS ${viewOf(app).name} for ${viewOf(app).pc}`;

/** The list, with what was said before. */
export const openWorks = single(async (app) => {
  keep(app, await app.hold(core.after.list(...where(app))));
  app.go("works");
  await askRenew(app);
});
function keep(app, view) {
  app.state.works = { choice: app.choice(), view };
  app.refresh();
}
/** `works`: how it went, or null if it has to be tried again. */
async function tell(app, id, works) {
  keep(app, await app.hold(core.after.tell(...where(app), id, works)));
}
async function openFix(app, id) {
  // Nothing else helps before the graphics have their driver.
  if (id === "picture" && waitsForDriver(app)) return app.go("graphics");
  app.state.fix = await app.hold(core.after.fix(...where(app), id));
  app.go("fix");
}

/** The graphics need one more step in macOS, and nobody has done it yet. */
const waitsForDriver = (app) => viewOf(app).graphics?.done === false;

// ---------------------------------------------------------------- the list
const TONE = { true: "good", false: "care", null: "" };
/** macOS in a ring with one piece for every check. */
export function ring({ release, name, checks }) {
  const C = 110, R = 104, step = 360 / checks.length;
  const at = (deg) => { const a = (deg - 90) * Math.PI / 180; return `${(C + R * Math.cos(a)).toFixed(2)} ${(C + R * Math.sin(a)).toFixed(2)}`; };
  const piece = (c, i) => `<path class="${TONE[c.answer]}" d="M${at(i * step + 5)}A${R} ${R} 0 0 1 ${at((i + 1) * step - 5)}"/>`;
  return `<div class="turns"><svg viewBox="0 0 220 220" aria-hidden="true">${checks.map(piece).join("")}</svg>${badge(release, name)}</div>`;
}
const said = (c, more) => (more && !c.answer ? '<span class="answer care">One more step</span>' : c.answer ? `<span class="answer">Works${dot("good")}</span>` : '<span class="answer">Not tried</span>');
const row = (c, more) => {
  const text = (detail, tone) => `<span class="tile">${icon(c.icon, 19)}</span>${words(c.title, detail, tone)}`;
  return c.answer === false
    ? `<div class="row">${text("You said that it does not work.", "care")}${button("Fix...", "primary", `data-fix="${c.id}" aria-label="Fix ${esc(c.title)}..."`)}</div>`
    : `<button class="row" data-ask="${c.id}">${text(more && !c.answer ? "First it needs something in macOS." : c.detail)}${said(c, more)}${icon("next", 13, 2.2)}</button>`;
};

export const works = page({
  id: "works",
  cls: "works",
  subtitle: forWhom,
  // Hackbook runs in macOS from Catalina on.
  status: (app) => (["high-sierra", "mojave"].includes(viewOf(app).release) ? "The same list is on the stick, for when you are in macOS." : "In macOS, “Open Hackbook” on the stick checks most of this by itself."),
  buttons: (app) => [{ label: "Open the Guide", act: () => app.go("after") }],
  view(app) {
    const view = viewOf(app);
    return split(`${ring(view)}<div class="caption"><b>${esc(view.works)}</b>${esc(view.left)}</div>`,
      `${heading("What works in macOS?", "Try each one in macOS, then tell Hackbook how it went.")}<div class="group checks">${view.checks.map((c) => row(c, c.id === "picture" && waitsForDriver(app))).join("")}</div>`);
  },
  mount(el, app) {
    const go = single((data) => (data.fix ? openFix(app, data.fix) : ask(app, data.ask)));
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-fix], [data-ask]");
      if (b) go(b.dataset).catch(app.fail);
    });
  },
});

async function ask(app, id) {
  if (id === "picture" && waitsForDriver(app)) return app.go("graphics");
  const { ask: q } = viewOf(app).checks.find((c) => c.id === id);
  const works = await app.sheet({
    wide: true,
    title: q.title,
    body: q.body,
    html: lines(q.steps, 1),
    buttons: [{ label: "Not Now", value: null }, { label: q.no, value: false }, { label: "Yes, It Works", kind: "primary", value: true }],
    cancel: null,
  });
  if (works !== null) await answer(app, id, works);
}

async function answer(app, id, works) {
  await tell(app, id, works);
  if (!works) return openFix(app, id);
  if (viewOf(app).done) return app.go("finish");
  if (app.onPage("fix")) app.go("works");
  else app.redraw();
}

// ---------------------------------------------------------------- graphics that need something in macOS
export const graphics = page({
  id: "graphics",
  cls: "came",
  subtitle: "Picture",
  status: "You can also do this later. macOS works until then, only slowly.",
  buttons(app) {
    const { instead } = viewOf(app).graphics;
    return [
      ...(instead ? [{ label: `Use ${instead.name} Instead...`, act: () => useOther(app, instead) }] : [{ label: "Back", act: () => app.backward() }]),
      { label: "Show the Steps", kind: "primary", act: () => app.go("patch") },
    ];
  },
  view(app) {
    const { text, rows, instead } = viewOf(app).graphics;
    return split(tower(0.62, true, kindOf(app.state.pc)),
      `${heading("Your graphics need one more step", text)}<div class="group things low">${rows.map((r) => `<div class="row"><span class="tile big">${icon(r.icon, 20)}</span>${words(r.title, r.text)}</div>`).join("")}</div>
      ${instead ? note("layers", "Would you rather not?", `macOS ${instead.name} still has the driver for this card, so it needs none of this.`) : ""}`);
  },
  mount(el) { mark(el, ["gpu"], "care"); },
});

async function useOther(app, { id, name }) {
  if (!await app.sheet({
    title: `Use macOS ${name} instead?`,
    body: `Hackbook makes new startup files for ${name}, and then you install it from the stick. That takes the place of the macOS that you have now, so copy your files to another drive first.\n\nNothing changes until you have chosen everything.`,
    buttons: [{ label: "Cancel", value: false }, { label: `Choose ${name}`, kind: "primary", value: true }],
    cancel: false,
  })) return;
  app.state.release = id;
  app.sync();
  app.go("choose");
}

const step = (l, i) => `<div class="row" role="listitem"><span class="num">${i + 1}</span>${words(l.title, l.detail)}${l.value ? `<span class="click">${esc(l.value)}</span>` : ""}</div>`;
export const patch = page({
  id: "patch",
  cls: "patch",
  subtitle: "Picture",
  status: "The file on the stick says these steps too.",
  tools: ["share", "print"],
  buttons: (app) => [{ label: "Back", act: () => app.backward() }, {
    label: "Done",
    kind: "primary",
    async act() {
      keep(app, await app.hold(core.after.graphicsDone(...where(app))));
      app.go("works");
      await ask(app, "picture");
    },
  }],
  view(app) {
    const { steps, never, notes } = viewOf(app).graphics;
    return `${heading("Bring back the graphics driver", "Do this in macOS, with internet. Then come back and tell Hackbook how it went.")}
      <div class="two"><div class="group lines" role="list">${steps.map(step).join("")}</div>
      <div>${never ? `<div class="never">${caution()}<b>Never choose this one</b><span class="click">${esc(never)}</span><p>It is made for real Macs and replaces your startup files. If the app offers to update OpenCore, say no.</p></div>` : ""}
      ${notes.map((n) => note(n.icon, n.title, n.text)).join("")}</div></div>`;
  },
});

// ---------------------------------------------------------------- what helps
const SIGN = {
  silent: '<span class="gone">' + icon("cross", 13, 3) + "</span>",
  now: '<span class="here"></span>',
  later: '<span class="ring"></span>',
};
const PART = { picture: "gpu", internet: "wifi" };

/** The PC, and what it starts in which order. */
const turnOn = (order, { release }) => `<div class="group told turn-on"><h3>${icon("power", 16, 2)}When you turn on this PC</h3>${order.map((o) => `<div class="row">${o.icon === "macos" ? badge(release) : `<span class="tile big">${icon(o.icon, 20)}</span>`}${words(o.title, o.text)}${o.when ? `<span class="when">${esc(o.when)}</span>` : ""}</div>`).join("")}</div>`;

function left(app) {
  const { state } = app, { fix } = state;
  if (fix.start) return tower(0.47, true, kindOf(state.pc)) + turnOn(fix.start.order, viewOf(app));
  if (fix.tried.length) {
    const one = ({ title, detail, state: now }) => `<li class="${now}">${SIGN[now]}<div><b>${esc(title)}</b>${detail ? `<small>${esc(detail)}</small>` : ""}</div></li>`;
    return `<div class="journey tried"><h3>Tried so far</h3><ol>${fix.tried.map(one).join("")}</ol><p>${esc(fix.about)}</p></div>`;
  }
  const view = viewOf(app), under = (title, text) => `<div class="caption"><b>${esc(title)}</b>${esc(text)}</div>`;
  if (fix.id === "usb") return usbStick("graphite") + under(fix.name, view.pc);
  if (PART[fix.id]) return tower(0.62, true, kindOf(state.pc)) + under(fix.name, view.pc);
  return badge(view.release, view.name) + under(fix.name, view.pc);
}

const cardText = ({ title, text }) => `<b>${esc(title)}</b><p>${esc(text)}</p>`;
const main = (c) => `<div class="group mend"><span class="tile big">${icon(c.icon, 20)}</span><div>${cardText(c)}</div>${button(c.button, "primary", 'data-card="0"')}</div>`;
const option = (c, i) => `<div class="row"><span class="tile">${icon(c.icon, 18)}</span>${words(c.title, c.text)}${button(c.button, i ? "" : "primary", `data-card="${i}"`)}</div>`;
const cards = (all) => (all.length > 1 ? `<div class="group options">${all.map(option).join("")}</div>` : all.map(main).join(""));

/** First something in macOS, and then the button here. */
const twoSteps = ([first], [card]) => `<div class="group told steps-here"><div class="row"><span class="num">1</span>${words(first.title, first.detail)}</div><div class="row"><span class="num">2</span>${words(card.title, card.text)}${button(card.button, "primary", 'data-card="0"')}</div></div>`;
const choices = (all, settled) => `<div class="group told">${all.map((c, i) => `<div class="row"><span class="tile big ${i || settled ? "" : "lead"}">${icon(c.icon, 20)}</span>${words(c.title, c.text)}${button(c.button, i || settled ? "" : "primary", `data-card="${i}"`)}</div>`).join("")}</div>`;
const startBody = ({ cards: all, steps, start }) => `${steps.length ? twoSteps(steps, all) : choices(all, start.settled)}${note(start.note.icon, start.note.title, start.note.text)}`;

export const fix = page({
  id: "fix",
  cls: "came",
  subtitle: ({ state }) => state.fix.name,
  status: ({ state }) => state.fix.start?.status ?? (state.fix.tried.length ? "Hackbook remembers what you have tried." : "Try one thing at a time."),
  buttons(app) {
    const { id, waiting, cards: all, start } = app.state.fix, no = viewOf(app).checks.find((c) => c.id === id).ask.no;
    return [
      { label: "Back", act: () => app.backward() },
      ...(id === "picture" && viewOf(app).graphics ? [{ label: "Show the Steps", act: () => app.go("patch") }] : []),
      ...(waiting ? [{ label: `Still ${no}`, act: () => still(app) }] : []),
      { label: "It Works Now", kind: waiting || !all.length || start?.settled ? "primary" : "", act: () => answer(app, id, true) },
    ];
  },
  view: (app) => split(left(app), `${heading(app.state.fix.title, app.state.fix.text)}${app.state.fix.start ? startBody(app.state.fix) : `${cards(app.state.fix.cards)}${lines(app.state.fix.steps, 1)}`}`),
  mount(el, app) {
    const { fix: now } = app.state;
    if (PART[now.id] && !now.tried.length) mark(el, [PART[now.id]], "care");
    const act = single((card) => ACTS[card.act.do](app, card));
    el.addEventListener("click", (e) => {
      const at = e.target.closest("[data-card]")?.dataset.card;
      if (at) act(now.cards[at]).catch(app.fail);
    });
  },
});

async function again(app) {
  app.state.fix = await app.hold(core.after.fix(...where(app), app.state.fix.id));
  app.redraw(true);
  app.say(`${app.state.fix.title}. ${app.state.fix.text}`);
}
async function still(app) {
  await tell(app, app.state.fix.id, false);
  await again(app);
}

const ACTS = {
  sound: putSound,
  startlist: startList,
  async files(app, { act }) {
    await makeFiles(app, act.id, () => tell(app, app.state.fix.id, null));
  },
  ports: (app) => checkPorts(app),
  async serial(app) {
    const { state } = app;
    if (!await app.sheet({
      title: "Make a new serial number?",
      body: "Sign out of iMessage and FaceTime in macOS first. Hackbook then makes the startup files again with the new number, and you put them on the stick.",
      buttons: [{ label: "Cancel", value: false }, { label: "New Number", kind: "primary", value: true }],
      cancel: false,
    })) return;
    if (!state.pc.demo) await core.newSerialNumber(state.pc.id);
    await tell(app, state.fix.id, null);
    await app.makeAgain();
  },
};

/** macOS in the start list of this PC: for the next start, for every start, or not any more. */
async function startList(app, { act: { step: which, ask: q } }) {
  if (!await app.sheet({
    wide: true,
    title: q.title,
    body: q.text,
    html: `<div class="group told">${q.rows.map((r) => `<div class="row"><span class="tile big">${icon(r.icon, 20)}</span>${words(r.title, r.text)}</div>`).join("")}</div>`,
    buttons: [{ label: "Cancel", value: false }, { label: q.yes, kind: "primary", value: true }],
    cancel: false,
  })) return;
  const change = (place) => app.hold(core.after.startList(...where(app), which, place), "Waiting for your permission...");
  let said = await change(null);
  if (said.several) {
    const place = await chooseDrive(app, said.several);
    if (!place) return;
    said = await change(place);
  }
  keep(app, await app.hold(core.after.list(...where(app))));
  await again(app);
  if (said.ready) await app.sheet({ title: said.ready.title, body: said.ready.text, html: lines(said.ready.steps, 1), buttons: [{ label: "OK", kind: "primary", value: true }], cancel: true });
}
const chooseDrive = (app, places) => app.sheet({
  title: "Which drive has macOS on it?",
  body: "Startup files from the stick are on more than one drive.",
  html: `<div class="group ways low">${places.map((p) => `<button class="row" data-id="${esc(p.id)}"><span class="tile big">${icon("drive", 18)}</span>${words(p.drive || "Drive without a name", p.systems.length ? `${listing.format(p.systems)} ${p.systems.length > 1 ? "start" : "starts"} from it too` : "No other system starts from it")}${icon("next", 14, 2.2)}</button>`).join("")}</div>`,
  buttons: [{ label: "Cancel", value: null }],
  cancel: null,
  mount: (el, close) => el.addEventListener("click", (e) => {
    const id = e.target.closest("[data-id]")?.dataset.id;
    if (id) close(id);
  }),
});

/** Changes only the number of the sound settings, right on the stick. */
async function putSound(app, { act: { number } }) {
  const { state } = app;
  let plan = { title: "Try other sound settings?", body: "This changes the startup files on the USB stick. The installer on it stays.", changes: [] };
  if (!state.pc.demo) {
    const id = await findStick(app);
    if (!id) return;
    plan = await app.hold(core.after.planSound(id, number), "Looking at the files...");
  }
  const line = ({ title, detail }) => `<div class="row">${icon("check", 16, 2.4)}${words(title, detail)}</div>`;
  if (!await app.sheet({
    title: plan.title,
    body: plan.body,
    html: `<div class="group changes" tabindex="0">${line({ title: `Sound settings number ${number}`, detail: "They take the place of the last ones." })}${line({ title: "The version from before is kept", detail: "You can go back to it in the editor at any time." })}</div>`,
    buttons: [{ label: "Cancel", value: false }, { label: "Put on the Stick", kind: "primary", value: true }],
    cancel: false,
  })) return;
  await app.hold(core.after.putSound(...where(app), number), "Changing the files on the stick...");
  keep(app, await app.hold(core.after.list(...where(app))));
  await app.newAdvice();
  await again(app);
}

/** The id of the drive with the startup files, or null. It waits until somebody has plugged it in. */
export async function findStick(app) {
  const { one } = await app.hold(starts.drives());
  if (one) return one;
  let shown = "", here = true;
  const choice = await app.sheet({
    title: "Plug in the USB stick",
    body: "Take the one that you start macOS from. It appears here by itself.",
    html: '<div class="found"></div>',
    buttons: [{ label: "Choose Folder...", value: "folder" }, { label: "Cancel", value: null }],
    cancel: null,
    mount(el, close) {
      const box = el.querySelector(".found");
      const show = ({ one: id, drives }) => {
        if (id) return close(id);
        const next = JSON.stringify(drives);
        if (next === shown) return;
        shown = next;
        box.innerHTML = drives.length ? `<div class="group ways low">${drives.map((d) => `<button class="row" data-id="${esc(d.id)}"><span class="tile big">${icon("drive", 18)}</span>${words(d.name, d.detail)}${icon("next", 14, 2.2)}</button>`).join("")}</div>` : "";
      };
      box.addEventListener("click", (e) => {
        const id = e.target.closest("[data-id]")?.dataset.id;
        if (id) close(id);
      });
      (async () => {
        show(await starts.drives());
        while (here) {
          const found = await starts.waitForDrive();
          if (here) show(found);
        }
      })().catch((error) => here && app.fail(error));
    },
  }).finally(() => { here = false; });
  return choice === "folder" ? starts.chooseDrive() : choice;
}

// ---------------------------------------------------------------- everything works
const THINGS = [
  ["usb", "Keep the USB stick", "If macOS ever stops starting, start from the stick. It still has files that work."],
  ["shield", "Before you update macOS", "Make a backup first. Then look here if this PC is ready for the new version.", "Look...", "look"],
  ["share", "Help others with the same PC", "Save a report of what works. It holds no serial numbers, and you decide where it goes.", "Save...", "save"],
];

export const finish = page({
  id: "finish",
  cls: "came finish",
  subtitle: forWhom,
  status: "You can come back to this page at any time.",
  buttons: (app) => [tellButton(app, finished), { label: "Open the Guide", act: () => app.go("after") }, { label: "Done", kind: "primary", act: () => app.startOver() }],
  view(app) {
    const view = viewOf(app);
    return split(`${ring(view)}<div class="caption"><b>Everything works</b>Checked by you</div>`,
      `${heading("Your PC is ready", view.ready)}<div class="group things">${THINGS.map(([glyph, title, text, label, act]) => `<div class="row"><span class="tile big">${icon(glyph, 20)}</span>${words(title, text)}${label ? button(label, "", `data-act="${act}"`) : ""}</div>`).join("")}</div>`);
  },
  mount(el, app) {
    el.addEventListener("click", (e) => {
      const act = e.target.closest("[data-act]")?.dataset.act;
      if (act === "save") app.saveReport();
      else if (act === "look") app.go("choose");
    });
  },
});

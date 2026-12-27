// "What did the screen show last?" The log ends where macOS takes over, so the person says the rest. `state.shown` is
// the picture and the line that were chosen, and `state.answer` what to try next: `Answer` in desk/src/why/screen.rs.
import * as core from "../core.js";
import { button, esc, heading, icon, onPick, radio, single, words } from "../parts.js";
import { connectAgent } from "../sheets.js";
import { stopped, tellButton } from "../tell.js";
import { canRestart, intoBios, keysCard } from "./guide.js";
import { appeared, back, didItHelp, howToRestart, journey, page, ready, showLog, split, tryOut, way } from "./return.js";

const { starts } = core;

// ---------------------------------------------------------------- the small screens
// What a screen can look like. The numbers and names in the texts are made up.
const EXITBS = `#[EB|LOG:INIT] 2026-12-27T14:31:52
#[EB|BST:FBS|+]
#[EB|LD:LF|IN] 0 1 <"BootKernelExtensions.kc">
#[EB|LD:LF|SZ] 0x3E1C000
#[EB|LD:LF|OUT] SUC
#[EB|RH:PF|+] <"im4m">
#[EB|KASLR:SLIDE] 128
#[EB|BA:CMD] -v keepsyms=1 debug=0x100
[EB|#LOG:EXITBS:START] 2026-12-27T14:31:58`.split("\n");
const RAN = `vm_page_bootstrap: 3948211 free pages, 229453 wired
kext submap [0xffffff7f80a00000 - 0xffffff8000000000]
zone leak detection enabled
standard timeslicing quantum is 10000 us
TSC Deadline Timer supported and enabled
AppleACPICPU: ProcessorId=1 LocalApicId=0 Enabled
AppleACPICPU: ProcessorId=2 LocalApicId=2 Enabled
AppleACPICPU: ProcessorId=3 LocalApicId=4 Enabled
AppleACPICPU: ProcessorId=4 LocalApicId=6 Enabled
Copyright (c) 1982, 1986, 1989, 1991, 1993
IOAPIC: Version 0x20 Vectors 64:183
ACPI: sleep states S3 S4 S5
pci (build 21:07:33 Oct 15 2025), flags 0x63008
[ PCI configuration begin ]`.split("\n");
const ROOT = `IOUSBHostFamily: port HS03 connected
AppleUSB20Hub: could not start
nvme: identify 512110190592 bytes
Got boot device = IOService:/AppleACPIPlatform
BSD root: waiting
apfs_module_start: load com.apple.filesystems.apfs
AppleKeyStore: starting
Waiting on <dict ID="0"><key>IOProviderClass</key>
Still waiting for root device
Still waiting for root device
Still waiting for root device
Still waiting for root device
Still waiting for root device
Still waiting for root device`.split("\n");
const PANIC = `panic(cpu 2 caller 0xffffff800c4e1b26): Kernel trap at
0xffffff7f8d2a41c0, type 14=page fault, registers:
CR0: 0x0000000080010033, CR2: 0x0000000000000018
RAX: 0x0000000000000000, RBX: 0xffffff8a5d11b000
RSP: 0xffffffb09e4d3c10, RBP: 0xffffffb09e4d3c60
Backtrace (CPU 2), Frame : Return Address
0xffffffb09e4d3630 : 0xffffff800c38f5dd
0xffffffb09e4d3680 : 0xffffff800c4d4a73
0xffffffb09e4d36c0 : 0xffffff800c4c509a
0xffffffb09e4d3710 : 0xffffff800c335a70
Process name corresponding to current thread: kernel_task
Mac OS version: Not yet set
Kernel version: Darwin Kernel Version 24.6.0
System uptime in nanoseconds: 4183620114`.split("\n");

const WIDE = 972, HIGH = 519;               // the glass of a screen that is 1000 wide
/** Text from the top, with the line that decides in white. `near`: only a few large lines. */
function written(list, strong, near) {
  const size = near ? 52 : 26.4, step = size * 1.29;
  const all = list.map((text, i) => `<text x="20" y="${(18 + step * i + step * .5 + size * .35).toFixed(1)}" ${i === strong ? 'class="now"' : ""}>${esc(text)}</text>`);
  return `<g class="${near ? "near" : "far"}" font-size="${size}">${all.join("")}</g>`;
}
const fit = (near) => Math.floor((HIGH - 30) / ((near ? 52 : 26.4) * 1.29));
const ends = (list, near, most = fit(near)) => {
  const last = list.slice(-most);
  return written(last, last.length - 1, near);
};
const middle = WIDE / 2, circle = HIGH * .19, slash = circle * .865 * .7071;
const PICTURES = {
  exitbs: (near) => ends(EXITBS, near, near ? 4 : fit(near)),
  stopped: (near) => ends(RAN, near),
  root: (near) => ends(ROOT, near),
  panic: (near) => written(PANIC.slice(0, fit(near)), 0, near),
  circle: () => `<g fill="none" stroke="#a9aaad" stroke-width="${circle * .27}"><circle cx="${middle}" cy="${HIGH / 2}" r="${circle * .865}"/><path d="M${middle - slash} ${HIGH / 2 - slash}L${middle + slash} ${HIGH / 2 + slash}"/></g>`,
  // No logo of anybody: only the place of the picture, and the bar below it.
  bar: () => `<rect x="${middle - 70}" y="${HIGH * .27}" width="140" height="140" rx="39" fill="#d9dadd"/><rect x="${WIDE * .33}" y="${HIGH * .72}" width="${WIDE * .34}" height="16" rx="8" fill="#4a4b4f"/><rect x="${WIDE * .33}" y="${HIGH * .72}" width="${WIDE * .34 * .46}" height="16" rx="8" fill="#f2f2f4"/>`,
  black: () => "",
  // The first screen of the PC, with a name that belongs to nobody.
  restarted(near) {
    const high = HIGH * .15, parts = [1.1, .5, .95, .75, 1.2];
    let at = middle - high * (parts.reduce((sum, part) => sum + part) + .28 * (parts.length - 1)) / 2;
    const name = parts.map((part) => {
      const block = `<rect x="${at.toFixed(1)}" y="${HIGH * .34}" width="${high * part}" height="${high}" rx="${high * .16}" fill="#8b8c91"/>`;
      at += high * (part + .28);
      return block;
    });
    return `${name.join("")}<g class="${near ? "near" : "far"}" font-size="${near ? 52 : 26.4}"><text x="${middle}" y="${HIGH - (near ? 72 : 36)}" text-anchor="middle">${near ? "Press Delete or F2" : "Press Delete or F2 to open the BIOS"}</text></g>`;
  },
};
/** A dark monitor with what it showed last. `near`: only the last lines, large enough to read in a small picture. */
const screen = (seen, near = false) => `<svg class="screen" viewBox="0 0 1000 575" aria-hidden="true">
  <defs><linearGradient id="case" x2="0" y2="1"><stop stop-color="#303136"/><stop offset="1" stop-color="#1a1b1e"/></linearGradient><linearGradient id="glass" x2=".55" y2=".75"><stop stop-color="#fff" stop-opacity=".08"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></linearGradient></defs>
  <rect width="1000" height="575" rx="30" fill="url(#case)"/><rect x="14" y="14" width="${WIDE}" height="${HIGH}" rx="17" fill="${seen === "black" ? "#121316" : "#060607"}"/>
  <svg x="14" y="14" width="${WIDE}" height="${HIGH}">${PICTURES[seen](near)}</svg><rect x="14" y="14" width="${WIDE}" height="${HIGH}" rx="17" fill="url(#glass)"/>
  <circle cx="500" cy="554" r="14" fill="#9cc8ff" opacity=".2"/><circle cx="500" cy="554" r="7" fill="#dfe9f5"/></svg>`;

// ---------------------------------------------------------------- the question
/** The names are those of `Seen` in engine/startlog/src/seen.rs. */
const CHOICES = [
  ["exitbs", "It stopped at EXITBS", "Nothing came after it"],
  ["stopped", "The text stopped", "In the middle, while it ran"],
  ["circle", "A circle with a line", "The line goes through it"],
  ["root", "Waiting for root", "The same line repeats"],
  ["bar", "The bar stands still", "Below the Apple logo"],
  ["black", "Black screen", "The fans run, nothing else"],
  ["restarted", "It restarted by itself", "The maker's logo is back"],
  ["panic", "Text with \u201cpanic\u201d", "Or a long list of drivers"],
];
/** `step`: what the person has done by hand before the screen showed it. */
const blank = (step = null) => ({ seen: null, line: "", type: false, step });

export const shown = page({
  id: "shown",
  status: "Choose the picture that looks most like it.",
  buttons: (app) => [
    back(app),
    { label: "None of These", act: () => app.go("none") },
    { label: "Continue", kind: "primary", disabled: !app.state.shown?.seen, act: () => goOn(app).catch(app.fail) },
  ],
  view({ state }) {
    const { seen, line } = state.shown ?? blank();
    const choice = ([id, title, detail]) => `<label class="shot">${radio("seen", id, id === seen, `${title}. ${detail}`)}${screen(id, true)}<b>${esc(title)}</b><small>${esc(detail)}</small><span class="radio"></span></label>`;
    return `${heading("What did the screen show last?", "Hackbook can see only the beginning of the start. What you saw tells the rest.")}
      <div class="shots" role="radiogroup" aria-label="What the screen showed last">${CHOICES.map(choice).join("")}</div>
      <label class="group typed">${icon("log", 20)}${words("Type the last line", "Only if you can read it")}<input class="field" id="last-line" type="text" maxlength="300" value="${esc(line)}" placeholder="For example: Still waiting for root device" autocomplete="off" spellcheck="false"></label>`;
  },
  mount(el, app) {
    const { state } = app;
    state.shown ??= blank();
    onPick(el, "seen", (id) => {
      state.shown.seen = id;
      app.refresh();
    });
    const field = el.querySelector("#last-line");
    field.addEventListener("input", () => { state.shown.line = field.value; });
    if (state.shown.type) field.focus();       // the person was asked for the line
    state.shown.type = false;
  },
});

const goOn = single(async (app) => {
  const { state } = app, { seen, line, step } = state.shown;
  // The page behind an answer can need a moment too, and until then nothing may be pressed twice.
  const ask = (helped) => app.hold(starts.saw(seen, line, helped, step).then((answer) => ready(app, answer)), "Looking for the next step...");
  let answer = await ask(null);
  if (answer.ask) {
    const helped = await didItHelp(app);
    if (helped === null) return;
    answer = await ask(helped);
  }
  state.shown.step = null;
  // Now it is known if the last change has helped.
  Object.assign(state.why, state.why.ask ? { ask: false, compared: null } : {});
  Object.assign(state, { answer, reason: answer.why });
  app.go(answer.why ? "reason" : "answer");
});

// ---------------------------------------------------------------- none of these
const OTHER = {
  good: (app) => appeared(app),
  async usual(app) {
    app.state.reason = await starts.passedBy();
    app.go("reason");
  },
  missed: async (app) => howToRestart(app, `${await starts.howToRestart()}\n\nTake a photo of the last lines on the screen, or film it with your phone.`),
  other: (app) => connectAgent(app),
};

export const none = page({
  id: "none",
  status: "Nothing is changed until you say so.",
  buttons: (app) => [back(app)],
  view: ({ state }) => split(journey(state.why), `${heading("What happened instead?", "Choose what comes closest.")}<div class="group ways three">
    ${way("good", "ran", "The installer appeared", "Or the list of languages, or macOS itself.")}
    ${way("usual", "usb", "My usual system started", "Or the PC found nothing to start from.")}
    ${way("missed", "camera", "I didn't see it", `Start from the ${state.why.stick ? "stick" : "drive"} again, and take a photo of the last lines.`)}
    ${way("other", "agent", "I saw something else", "Show a photo of it to Claude, ChatGPT or another agent.")}</div>`),
  mount(el, app) {
    const go = single((id) => OTHER[id](app));
    el.addEventListener("click", (e) => {
      const id = e.target.closest("[data-way]")?.dataset.way;
      if (id) go(id).catch(app.fail);
    });
  },
});

// ---------------------------------------------------------------- what to try next
/** The steps have numbers. The signs show how it can go on. */
function follows(list) {
  let count = 0;
  const row = ({ glyph, title, detail, ask }) => `<div class="row" role="listitem">${glyph ? `<span class="accent sign">${icon(glyph, 20)}</span>` : `<span class="num">${count += 1}</span>`}${words(title, detail)}${ask ? button("Choose...", "", 'data-act="other"') : ""}</div>`;
  return `<h3>What comes next</h3><div class="group lines follows" role="list">${list.map(row).join("")}</div>`;
}
const LABEL = { change: "Try This...", bios: "Restart into the BIOS...", line: "Type the Line..." };
/** The keys stand below it if Hackbook can't restart this PC into the BIOS. */
function changeCard(app, { id, glyph, title, text, act }, restart) {
  const byKey = act === "bios" && !canRestart(app);
  const press = act && !byKey ? button(id === "back" ? "Take It Back..." : LABEL[act], act === "line" && restart ? "" : "primary", `data-act="${act}"`) : "";
  return `<h3>Try this one change</h3><div class="group mend"><span class="tile big">${icon(glyph, 20)}</span><div><b>${esc(title)}</b><p>${esc(text)}</p></div>${press}</div>${byKey && app.state.bios.open ? keysCard(app) : ""}`;
}

/** Only one for the whole page, which is drawn again in between. A second press must not count for the next card. */
const didNotHelp = single(async (app, missing) => {
  const { state } = app, next = starts.didNotHelp(state.answer.card.id, missing).then((answer) => ready(app, answer));
  state.answer = await app.hold(next, "Looking for the next step...");
  app.replace("answer");
});

/** Back to the question, with the same picture. */
function typeLine(app) {
  app.state.shown = { ...blank(), seen: app.state.answer.seen, type: true };
  app.go("shown");
}

export const answer = page({
  id: "answer",
  status: ({ state }) => (state.answer.card ? "Try one change at a time." : "Nothing is changed until you say so."),
  buttons(app) {
    const { card, restart, log, line, tried, missing, type_line: typed } = app.state.answer;
    const agent = (kind = "") => ({ label: "Connect an AI Agent...", kind, act: () => connectAgent(app) });
    const tell = tellButton(app, () => stopped(app, line, tried));
    if (!card) return [back(app), tell, agent("primary")];
    const typing = { label: "Type a Line...", act: () => typeLine(app) };
    if (card.act === "change" && typed) return [back(app), typing, agent()];
    if (card.act === "change") return [back(app), ...(log ? [{ label: "Show Log", act: () => showLog(app) }] : []), agent()];
    if (card.id === "typeLine") return [back(app), agent()];
    return [
      back(app),
      ...(missing ? [{ label: missing, act: () => didNotHelp(app, true).catch(app.fail) }] : tried.length ? [tell] : []),
      // Whether it has worked is on the drive, so nobody has to say it.
      typed ? typing : { label: "It Did Not Help", act: () => didNotHelp(app, false).catch(app.fail) },
      // The card has the main button if the way leads through the BIOS.
      ...(restart && !(card.act === "bios" && canRestart(app)) ? [{ label: "How to Restart...", kind: "primary", act: () => howToRestart(app, restart) }] : []),
    ];
  },
  view(app) {
    const { state: { answer: a } } = app;
    const [, title] = CHOICES.find(([id]) => id === a.seen);
    return split(`<h3>What you saw</h3>${screen(a.seen)}<div class="caption"><b>${esc(title)}</b><span class="line">${a.line ? `You typed: ${esc(a.line)}` : "You typed no line"}</span></div>`,
      `<span class="pill care">${icon("help", 13, 2.6)}Not certain</span>${heading(a.title, a.text)}${a.again ? `<p class="compared">${icon("again", 16)}${esc(a.again)}</p>` : ""}
      ${a.card ? changeCard(app, a.card, a.restart) : ""}${a.next.length ? follows(a.next) : ""}`);
  },
  mount(el, app) {
    const { state } = app;
    const act = single(async (what) => {
      const { card } = state.answer;
      // After a refusal the page has the keys instead of the button.
      if (what === "bios") return (await intoBios(app, { ...card, on: state.why.stick ? "USB stick" : "drive" })) === false && app.replace("answer");
      if (what === "change") return tryOut(app, card.id, state.answer);
      if (what !== "other") return typeLine(app);
      state.shown = blank(card.id);
      app.go("shown");
    });
    el.addEventListener("click", (e) => {
      const what = e.target.closest("[data-act]")?.dataset.act;
      if (what) act(what).catch(app.fail);
    });
  },
});

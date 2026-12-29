// Pages where the person decides: the terms, the version and drive, the Windows key. The USB stick is in stick.js.
import * as core from "../core.js";
import { badge, button, caution, esc, heading, icon, infoRow, listing, onPick, radio, note, small, words } from "../parts.js";
import { askStart, readNotes } from "../sheets.js";
import { askTable, toPorts } from "./ports.js";
import { known } from "./guide.js";

const back = (app) => ({ label: "Back", act: () => app.back() });
const next = (act, on) => ({ label: "Continue", kind: "primary", disabled: !on, act });

// ---------------------------------------------------------------- before you go on
const TERMS = [
  ["about", "It may not work", "PCs are not made for macOS. Most steps can be undone, but nobody can promise a result."],
  ["shield", "Files can be lost", "Back up everything you care about. Picking the wrong drive later would erase it."],
  ["doc", "Apple's licence", "Apple allows macOS only on Apple computers. Going ahead is your decision."],
  ["clock", "There is an end date", "macOS Tahoe is the last version that Hackbook supports. Apple made macOS 27 only for its own chips."],
];

export const terms = {
  id: "terms",
  step: 1,
  title: "Before You Go On",
  subtitle: (app) => app.state.pc.report.pc,
  status: "Nothing on this PC was changed.",
  buttons: (app) => [back(app), next(() => app.go("choose"), app.state.agreed)],
  view: (app) => `${heading("Four things to know first", app.state.pc.demo ? "Take a minute to read these. You can stop at any point before the USB stick is made." : "Take a minute to read these. You can stop at any time.")}
    <div class="group tall wide">${TERMS.map(([name, title, detail]) => infoRow(name, 26, title, detail)).join("")}</div>
    <label class="group agree"><input class="hidden" type="checkbox" ${app.state.agreed ? "checked" : ""}><span class="tick">${icon("check", 11, 3)}</span>I understand, and I want to continue</label>`,
  mount(el, app) {
    const box = el.querySelector(".agree input");
    box.addEventListener("change", () => {
      app.state.agreed = box.checked;
      app.sync();
    });
  },
};

// ---------------------------------------------------------------- version and drive
/** Hackbook can make files for this version, so it can be chosen. */
const canMake = (c) => c.possible && !c.not_yet;

/** What is chosen now. Fills in the suggestions when nothing is chosen yet. */
function chosen({ state }) {
  const { choices, report, drive: suggested } = state.pc;
  const possible = choices.filter(canMake);
  const best = possible.find((c) => c.recommended);
  const version = possible.find((c) => c.id === state.release) ?? best ?? possible[0];
  const drive = report.drives.find((d) => d.id === state.drive) ?? report.drives.find((d) => d.id === suggested);
  state.release = version?.id ?? null;
  state.drive = drive?.id ?? null;
  return { possible, best, version, drive };
}

const card = (c, on) => `<label class="version">${radio("version", c.id, on, `macOS ${c.name}, version ${c.number}. ${c.label.replace("\n", ". ")}`)}
  ${badge(c.id, c.name)}<b>macOS ${esc(c.number)}</b>${small(c.label, c.tone)}<span class="radio"></span></label>`;

/** More than five versions need two rows, so each card gets smaller and the drives stay in view. */
const smallCard = (c, on) => `<label class="version small">${radio("version", c.id, on, `macOS ${c.name}, version ${c.number}. ${c.label.replace("\n", ". ")}`)}
  ${badge(c.id)}<div><b>${esc(c.name)}</b>${small(`macOS ${c.number}`)}${small(c.label, c.tone)}</div></label>`;

/** Versions that can't be chosen. Those that Hackbook can't make yet stand apart from those that this PC can't run. */
function others(pc, free) {
  const later = pc.choices.filter((c) => c.not_yet), tooOld = pc.older ? pc.choices.filter((c) => !c.possible) : [];
  if (!full({ pc })) return older(pc);
  if (!later.length && !tooOld.length) return "";
  const names = (list) => listing.format(list.map((c) => c.name));
  const badges = (list) => `<div class="badges">${list.map((c) => badge(c.id)).join("")}</div>`;
  const why = reasons(later);
  return `<div class="group others" ${free ? `style="grid-column: span ${free}"` : ""}>
    ${later.length ? `<div class="row">${words(later[0].label, `${names(later)}. ${why.length === 1 ? `${why[0].title}.` : "Each has its own reason."}`)}${badges(later)}${button("Learn More...", "", "data-why")}</div>` : ""}
    ${tooOld.length ? `<div class="row">${words(pc.older.title, `${names(tooOld)}. ${pc.older.body}`)}${badges(tooOld)}</div>` : ""}</div>`;
}

/** Each reason once: {title, body, names}. */
function reasons(later) {
  const found = new Map();
  for (const { name, not_yet: { title, body } } of later) found.set(body, { title, body, names: [...(found.get(body)?.names ?? []), name] });
  return [...found.values()];
}
const readWhy = (app) => {
  const why = reasons(app.state.pc.choices.filter((c) => c.not_yet));
  const cores = app.state.pc.asks_cores ? { label: "Enter Cores...", act: app.tellCores } : null;
  return readNotes(app, "Not in Hackbook yet", why.map((w) => (why.length === 1 ? w : { title: listing.format(w.names), body: `${w.title}. ${w.body}` })), cores);
};

function older({ choices, older: why }) {
  const tooOld = choices.filter((c) => !c.possible);
  if (!tooOld.length || !why) return "";
  const list = tooOld.map((c) => `<li>${badge(c.id)}<div><b>${esc(c.name)}</b><small>macOS ${esc(c.number)}</small></div></li>`).join("");
  return `<div class="group older">${words(why.title, why.body)}<ul>${list}</ul></div>`;
}

const sign = (warned) => (warned ? `<span class="warned" role="img" aria-label="There is a note about this drive">${caution(18)}</span>` : "");

/** "Windows and Linux" */
const both = (names) => listing.format(names);
/** What goes with a drive on another one: its system can't start any more. */
const alsoStarts = (d) => (d.starts?.length ? ` ${both(d.starts)} on another drive can't start without it.` : "");

function driveRow(d, suggested, on, warned, opened, windowsStays) {
  const own = d.running ? [opened ? "the system of that PC" : "this system"] : [];
  const [text, tone] = d.running || d.systems?.length ? [`Erases ${both([...own, ...d.systems ?? [], opened ? "all files" : "your files"])}.`, "care"]
    : d.in_use ? [`${opened ? "That PC was using it." : "This PC is using it now."} Erases all files on it.`, "care"]
    : d.unsure ? ["May hold Windows. Erases everything.", "care"]
    : d.empty ? [`${d.id === suggested ? "Recommended. " : ""}Empty${windowsStays ? ", so Windows stays as it is" : ""}.`]
    : [`Erases all files on it.${windowsStays ? " Windows stays as it is." : ""}`, "care"];
  return `<label class="row">${radio("drive", d.id, on)}<span class="radio"></span>${icon("drive", 26, 1.5)}${words(`${d.name}, ${d.size}`, text, tone)}${sign(warned)}</label>`;
}

/** The core's title of the note that a version has if it may not show some drives. */
const ABOUT_DRIVES = "The installer may not show your drive";

/** What to know about the version and the drive. The one that was picked last comes first. Once a drive is chosen, only its own note speaks of drives. */
function remarks({ version, drive }, picked) {
  const about = version?.drives[drive?.id], own = about ? [{ ...about, caution: true }] : [];
  const general = (version?.notes ?? []).filter((n) => !drive || n.title !== ABOUT_DRIVES);
  return picked === "drive" ? [...own, ...general] : [...general, ...own];
}
function remarkBox(notes) {
  if (!notes.length) return "";
  const [{ title, body, caution: loud }] = notes;
  return note(loud ? "caution" : "about", title, body).replace(/<\/div>$/, `${notes.length > 1 ? button(`${notes.length - 1} More...`, "", "data-more") : ""}</div>`);
}
/** The page needs room for notes, so the versions are smaller. It stays like this for every choice. */
const full = ({ pc }) => pc.choices.some((c) => c.not_yet || c.notes.length || Object.keys(c.drives).length);

const thisPc = ({ opened }) => (opened ? "that PC" : "this PC");
const factsTitle = (version, state) => `With ${version?.name ?? "macOS"} on ${thisPc(state)}`;
const factRows = (version) => (version?.facts ?? []).map((f) => `<div class="row">${esc(f.title)}<span>${esc(f.answer)}</span></div>`).join("");

/** Asks about risky choices. Nothing is stored until every question is answered. */
async function leaveChoose(app) {
  const { state } = app;
  let { best, version, drive } = chosen(app);
  // Nothing is erased or built from here, so there is nothing to confirm.
  if (state.opened && !state.pc.demo) return void await app.sheet({
    title: "Build the files on that PC",
    body: "This report comes from another PC. The startup files need details that only that PC has. Open Hackbook there and check it.",
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
  const more = alsoStarts(drive), gone = drive.systems ?? [];
  if (drive.running || (drive.unsure && !gone.length)) {
    const now = drive.running;
    if ("keep" !== await app.sheet({
      title: now ? "Erase the system you are using now?" : `Erase everything on the ${drive.name}?`,
      body: now ? `Installing here deletes ${both(["the running system", ...gone, "your programs", "all your files"])} on the ${drive.name}. This cannot be undone.${more}\n\nHackbook goes with it. If macOS does not start then, you need another computer to change the USB stick.`
        : `Hackbook could not see what is on this drive. It may hold Windows or your files. Installing macOS deletes all of it, and this cannot be undone.${more}`,
      buttons: [{ label: "Use This Drive", kind: "danger", value: "keep" }, { label: "Cancel", kind: "primary", value: null }],
    })) return;
  } else if (gone.length) {
    const other = state.pc.report.drives.find((d) => d.id === state.pc.drive && d.id !== drive.id);
    const answer = await app.sheet({
      title: `Use the drive with ${both(gone)} on it?`,
      body: `Installing here deletes ${both([...gone, "your programs", "all your files"])} on the ${drive.name}.${more}`,
      buttons: [
        { label: "Use This Drive", kind: "danger", value: "keep" },
        other ? { label: `Use ${other.name}`, kind: "primary", value: "switch" } : { label: "Cancel", kind: "primary", value: null },
      ],
    });
    if (!answer) return;
    if (answer === "switch") drive = other;
  }
  if (!drive.systems?.length && !drive.empty && !drive.running && !drive.unsure && "keep" !== await app.sheet({
    title: `Erase everything on the ${drive.name}?`,
    body: `${drive.in_use ? "Your present system is using this drive. " : ""}Installing macOS deletes all files on it. This cannot be undone.${alsoStarts(drive)}`,
    buttons: [{ label: "Use This Drive", kind: "danger", value: "keep" }, { label: "Cancel", kind: "primary", value: null }],
  })) return;
  if (!state.pc.demo) {
    for (const { title, body } of await app.hold(core.questions(state.pc.id, version.id, drive.id))) {
      const yes = await app.sheet({ title, body, buttons: [{ label: "Continue Anyway", value: true }, { label: "Cancel", kind: "primary", value: false }], cancel: false });
      if (!yes) return;
    }
  } else if (version.id === "tahoe") {
    const advice = best ? ` ${best.name} is the safer choice.` : "";
    const answer = await app.sheet({
      title: "Try an experimental version?",
      body: `Tahoe may not start with your graphics card, and built-in sound may stay silent.${advice}`,
      buttons: [
        { label: "Use Tahoe", kind: "", value: "keep" },
        best ? { label: `Use ${best.name}`, kind: "primary", value: "switch" } : { label: "Cancel", kind: "primary", value: null },
      ],
    });
    if (!answer) return;
    if (answer === "switch") version = best;
  }
  state.release = version.id;
  state.drive = drive.id;
  state.confirmed = app.choice();
  if (state.wanted && state.wanted.choice !== state.confirmed) Object.assign(state, { wanted: null, making: false });
  app.sync();
  if (state.pc.demo) return app.go("build");
  // Files with other USB ports than the person wants are not the ones to go on with.
  if (state.built && !app.isOld()) return await app.filesThere() ? app.go("files") : app.filesGone();
  if (!state.system.build) return void await app.sheet({ ...state.system.note, buttons: [{ label: "OK", kind: "primary", value: null }] });
  await toPorts(app);
}

/** The last questions before the build of a real PC. The version and the drive are chosen. */
export async function startBuild(app) {
  const { state } = app, version = state.pc.choices.find((c) => c.id === state.release);
  if (!await askTable(app) || !await askStart(app)) return;
  const wanted = state.wanted?.choice === app.choice() ? state.wanted.tries : null;
  const [before, unused] = await app.hold(Promise.all([core.triesSoFar(state.pc.id, version.id), core.choiceWithoutUse(state.pc.id)]));
  const last = wanted ?? before;
  const own = [state.last, state.builds[app.choice()]].some((made) => made?.edited && (made.release ?? version.id) === version.id);
  const changes = last.length === 1 ? "the change" : `the ${last.length} changes`;
  const answer = await app.sheet({
    title: "Build the startup files now?",
    body: `${wanted?.length ? `The new files have ${changes} that you chose. To leave ${last.length === 1 ? "it" : "them"} out, choose Start Fresh.\n\n` : last.length ? `The new files keep ${changes} that you used last time for macOS ${version.name}. To leave ${last.length === 1 ? "it" : "them"} out, choose Start Fresh.\n\n` : ""}Hackbook downloads OpenCore and the drivers for your parts. Your system may ask for your password, so that Hackbook can read how this PC is built. Nobody has tested the result on a PC like yours yet, so keep a backup of your files.${own ? "\n\nWhat you or an AI agent changed in the editor is not in the new files. The changed files stay on this PC, and Edit Startup Files on the first page opens them." : ""}`,
    html: (unused ? note("caution", unused.title, unused.body) : "") + (state.pc.limit ? note("about", state.pc.limit.title, state.pc.limit.body) : ""),
    buttons: [{ label: "Cancel", value: null }, ...(last.length ? [{ label: "Start Fresh", value: "fresh" }] : []), { label: "Build", kind: "primary", value: "build" }],
  });
  if (!answer) return;
  Object.assign(state, { tries: answer === "fresh" ? [] : last, making: true });
  app.sync();                           // finished files don't count now, so the build page starts the job
  app.go("build");
}

export const choose = {
  id: "choose",
  step: 1,
  title: "Choose macOS",
  cls: ({ state }) => (full(state) ? "full" : ""),
  subtitle: (app) => app.state.pc.report.pc,
  status(app) {
    const { drive } = chosen(app);
    return drive ? `You will pick ${drive.name} again in Apple's installer.` : "Choose the drive for macOS.";
  },
  buttons(app) {
    const { version, drive } = chosen(app);
    return [back(app), next(() => leaveChoose(app), version && drive)];
  },
  view(app) {
    const { pc } = app.state;
    const { possible, best, version, drive } = chosen(app);
    const drives = [...pc.report.drives].sort((a, b) => (b.id === pc.drive) - (a.id === pc.drive));
    const advice = best ? `Not sure? Keep ${best.name}. It is the best match for ${thisPc(app.state)}.` : pc.demo ? `Only an experimental version works with ${thisPc(app.state)}.` : `No version is a clear match for ${thisPc(app.state)}. The words under each name say why.`;
    const small = possible.length > 5 || full(app.state);
    // The second row of versions has room for the others, if there is only one kind of them.
    const free = full(app.state) && possible.length > 5 && !(pc.older && pc.choices.some((c) => c.not_yet)) ? 10 - possible.length : 0;
    return `${heading("Choose a version", advice)}
      <div class="cards5"><div role="radiogroup" aria-label="macOS version">${possible.map((c) => (small ? smallCard : card)(c, c === version)).join("")}</div>${free ? others(pc, free) : ""}</div>
      ${free ? "" : others(pc)}
      <div class="two">
        <div><h3 id="install-on">Install on</h3><div class="group drives" role="radiogroup" aria-labelledby="install-on">${drives.map((d) => driveRow(d, pc.drive, d === drive, version?.drives[d.id], app.state.opened, drives.some((other) => other !== d && other.has_windows))).join("")}</div></div>
        <div><h3 class="facts-title">${esc(factsTitle(version, app.state))}</h3><div class="group facts">${factRows(version)}</div></div>
      </div><div class="remarks">${remarkBox(remarks({ version, drive }))}</div>`;
  },
  mount(el, app) {
    let picked = "version";
    const tell = () => {
      const notes = remarks(chosen(app), picked);
      el.querySelector(".remarks").innerHTML = remarkBox(notes);
      if (notes.length) app.say(`${notes[0].title}. ${notes[0].body}`);
    };
    el.addEventListener("click", (e) => {
      const b = e.target.closest("[data-why], [data-more]");
      if (b) (b.matches("[data-why]") ? readWhy(app) : readNotes(app, "Good to know about your choice", remarks(chosen(app), picked))).catch(app.fail);
    });
    onPick(el, "version", (id) => {
      app.state.release = id;
      app.sync();
      const { version } = chosen(app);
      el.querySelector(".facts-title").textContent = factsTitle(version, app.state);
      el.querySelector(".facts").innerHTML = factRows(version);
      for (const input of el.querySelectorAll('[name="drive"]')) {
        const row = input.closest(".row");
        row.querySelector(".warned")?.remove();
        row.insertAdjacentHTML("beforeend", sign(version.drives[input.value]));
      }
      picked = "version";
      tell();
    });
    onPick(el, "drive", (id) => {
      app.state.drive = id;
      app.sync();
      picked = "drive";
      tell();
    });
  },
};

// ---------------------------------------------------------------- the Windows key
const KEYS = [
  ["saved", "I have saved my key", "It has 48 numbers. Keep it on paper or on your phone, not only on this PC."],
  ["off", "Encryption is off on this PC", "In Windows, search for BitLocker or Device encryption. If it says Off, you don't need a key."],
];
const NO_WINDOWS = ["none", "There is no Windows on this PC", "Hackbook could not see it for sure. If you never use Windows here, choose this."];
const WHERE = "On your phone, open aka.ms/myrecoverykey and sign in with the account you use for Windows.\nNot there? In Windows, search for Manage BitLocker and choose Back up your recovery key. For a work or school PC, ask its IT team.";
/** Nobody may be asked for a key as if there was a Windows for sure. */
const windowsSeen = ({ pc }) => pc.report.drives.some((d) => d.has_windows);
const losesWindows = ({ pc, drive }) => pc.report.drives.find((d) => d.id === drive)?.has_windows;
function keyWords(state) {
  if (losesWindows(state)) return ["Keep a way back until macOS works", "Windows stays until you erase its drive. Until then it may ask for a recovery key."];
  if (windowsSeen(state)) return ["Make sure you can get back into Windows", "Windows may ask for a recovery key after the next steps. Without it you can't open your files."];
  return ["If Windows is on this PC, save its key first", "Windows may ask for a recovery key after the next steps. Without it you can't open its files."];
}

export const key = {
  id: "key",
  step: 4,
  title: "Install",
  subtitle: "Your USB stick is ready",
  status: "Hackbook never asks for the key itself.",
  buttons: (app) => [back(app), next(() => app.go("settings"), app.state.key)],
  /** The guide says whether the key matters on this PC. It is always there before this page. */
  isAsked: (app) => known(app)?.key !== null,
  view: ({ state }) => `${heading(...keyWords(state))}
    <div class="group tall wide" role="radiogroup" aria-label="Windows recovery key">${(windowsSeen(state) ? KEYS : [...KEYS, NO_WINDOWS]).map(([id, title, detail]) => `<label class="row">${radio("key", id, state.key === id)}<span class="radio"></span>${words(title, detail)}</label>`).join("")}</div>
    ${note("lock", "Where to find the key", WHERE, "wide").replace("\n", "<br>")}`,
  mount(el, app) {
    onPick(el, "key", (id) => {
      app.state.key = id;
      app.refresh();
    });
  },
};

// The editor for startup files: its pages, and the sheets that belong to it. It has its own sidebar and toolbar.
import * as core from "../core.js";
import { button, caution, dot, esc, heading, icon, lines, listing, note, onPick, radio, single, usbStick, tower, kindOf, words } from "../parts.js";

const SECTIONS = [["overview", "Overview", "shield"], ["options", "Start Options", "sliders"], ["drivers", "Drivers", "cpu"], ["tables", "Hardware Tables", "layers"],
  ["devices", "Devices", "gpu"], ["mac", "Mac Model", "about"], ["menu", "Start Menu", "phone"], ["all", "All Settings", "gear"]];
const NUMBERS = ["One thing needs", "Two things need", "Three things need", "Four things need", "Five things need", "Six things need"];
const count = (n, one, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
const changes = ({ frame }) => frame.changes;

// ---------------------------------------------------------------- state
// `state.editor` is null, or {frame, section, trail, words, page, reveal, typing}. `frame` and `page` come from Rust. `trail` are
// the places that were opened inside a section, and `words` is the search. `typing`: a field has something that is not
// sent yet.
// `moving`: how many answers are on the way after which a row can be in another place. `movedAt`: when the last one came.
export const begin = (frame) => ({ frame, section: "overview", trail: [], words: "", page: null, reveal: false, typing: false, moving: 0, movedAt: 0 });

/** One after the other, so that a value typed last counts before the page changes. */
let line = Promise.resolve();
const queue = (work) => {
  const mine = line.then(work);
  line = mine.catch(() => {});
  return mine;
};

const wanted = ({ section, trail, words }) => (words ? { search: words } : trail.length ? { path: trail.at(-1) } : section === "overview" ? null : { section });

/** Gets the page that belongs to the state, and puts it on the screen. `fresh`: it is another page. */
async function load(app, fresh) {
  const ed = app.state.editor;
  if (!ed) return;
  const { frame, page } = await core.editor.page(wanted(ed), ed.reveal);
  if (ed !== app.state.editor) return;
  Object.assign(ed, { frame, page, typing: fresh ? false : ed.typing });
  // What was open is gone, for example after "Undo".
  if (ed.trail.length && !ed.words && page && !page.groups.some((g) => g.rows.length || g.add) && !page.exists) {
    ed.trail.pop();
    return load(app, true);
  }
  app.guard(changes(ed) > 0 || ed.typing);
  if (!fresh) return app.update();
  app.redraw(true);
  app.say(page ? `${page.title}. ${page.note}` : "Overview");
}
/** Until the answer is there, the rows on the screen can be old ones. A press on them would change something else. */
const move = (app, work) => {
  const ed = app.state.editor;
  ed.moving++;
  return work().finally(() => { ed.moving--; ed.movedAt = performance.now(); });
};
const visit = (app, to) => move(app, () => {
  Object.assign(app.state.editor, to);
  return queue(() => load(app, true));
});
/** Changes something. After an error the page shows what is really there. */
const change = (app, work) => queue(async () => {
  try {
    return await work();
  } finally {
    await load(app, false);
  }
});
const edit = (app, what) => change(app, () => core.editor.edit(what));
/** A change after which rows can have other places. */
const shift = (app, work) => move(app, () => change(app, work));
/** What stands in a field counts, also if the person has not left it yet. */
const settle = async (app) => {
  const at = document.activeElement;
  if (app.state.editor && at?.matches("#page [data-set]")) await send(app, at);
  await line;
};

// ---------------------------------------------------------------- rows
const path = (value) => esc(JSON.stringify(value));
const field = (row, text, kind, name) => `<input type="text" class="field ${kind}" value="${esc(text)}" aria-label="${esc(name)}" spellcheck="false" autocomplete="off" ${kind === "number" ? 'inputmode="numeric"' : ""} data-set>`;

function control(row, ed, off) {
  const c = row.control, name = row.title;
  const input = (text, kind) => (off ? `<span class="fixed">${esc(text) || "Empty"}</span>` : field(row, text, kind, name));
  switch (c.kind) {
    case "switch": return `<button class="switch" role="switch" aria-checked="${c.on}" aria-label="${esc(name)}" data-switch ${off ? "disabled" : ""}><i></i></button>`;
    case "number": return input(c.text, "number");
    case "text": return input(c.text, "words");
    case "data": return input(c.text, "bytes");
    case "choice": return `<span class="popup"><select aria-label="${esc(name)}" data-choice ${off ? "disabled" : ""}>${c.choices.map((v) => `<option value="${esc(v)}" ${v === c.value ? "selected" : ""}>${esc(v) || "Empty"}</option>`).join("")}</select></span>`;
    case "bits": return `<span class="fixed">${c.bits.filter((b) => b.on).length} of ${c.bits.length} on</span>${button(off ? "Show..." : "Choose...", "", "data-bits")}`;
    case "unset": return `<span class="fixed">Not set</span>${off ? "" : button("Set", "", "data-usual")}`;
    case "private": return c.text !== null ? input(c.text, "bytes") : `<span class="fixed">${c.empty ? "None yet" : "Hidden"}</span>`;
    case "unreadable": return '<span class="fixed">Can\'t be shown</span>';
    default: return row.open && c.count ? `<span class="fixed">${c.count}</span>` : "";
  }
}

/** The name that OpenCore uses, or the version of a driver. */
const aside = (row) => row.detail || (row.key && !row.key.toLowerCase().startsWith(row.title.toLowerCase()) ? row.key : "");

function rowOf(row, ed) {
  const off = !!ed.frame.readOnly, small = (text, cls = "") => (text ? `<small class="${cls}">${esc(text)}</small>` : "");
  return `<div class="row ${row.inner ? "inner" : ""} ${row.open ? "opens" : ""}" role="listitem" data-path="${path(row.path)}" ${row.open ? `data-open="${path(row.open)}"` : ""} ${row.option ? `data-option="${esc(row.option)}"` : ""}>
    <div class="about"><b>${esc(row.title)}${aside(row) ? `<i>${esc(aside(row))}</i>` : ""}${row.changed ? '<em title="Changed, not saved yet" aria-label="Changed"></em>' : ""}</b>${small(row.note)}${row.missing ? small("The file is missing.", "care") : ""}${ed.words ? small(row.place, "place") : ""}</div>
    ${row.update && !off ? button(`Update to ${row.update}`, "low", "data-update") : ""}${control(row, ed, off)}
    ${row.remove && !row.open && !off ? `<button class="round" aria-label="Remove ${esc(row.title)}" title="Remove" data-remove>${icon("minus", 14, 2.2)}</button>` : ""}
    ${row.open ? `<button class="round" aria-label="Open ${esc(row.title)}" data-go>${icon("next", 15, 2)}</button>` : ""}</div>`;
}

const ADDS = { kext: "Add Driver...", table: "Add Table...", driver: "Add Driver...", tool: "Add Tool...", entry: "Add Entry", key: "Add Value...", word: "Add Line...", group: "Add Group...", option: "Add Option..." };
const addLabel = ({ kind }, section) => (kind === "group" && section === "devices" ? "Add Device..." : ADDS[kind]);

function groupOf(g, i, ed) {
  const off = !!ed.frame.readOnly;
  const last = g.add && !off ? `<button class="row new" data-add="${i}">${icon("add", 15, 2.2)}${addLabel(g.add, ed.section)}</button>` : "";
  if (!g.rows.length && !last) return g.title || ed.words ? "" : `<div class="group rows"><p class="none">Nothing is set here.</p></div>`;
  return `${g.title ? `<div class="over"><h3>${esc(g.title)}</h3>${g.note ? `<small>${esc(g.note)}</small>` : ""}${g.remove && !off ? `<button class="link" data-drop="${i}">Remove...</button>` : ""}</div>` : ""}
    <div class="group rows" role="list" ${g.title ? `aria-label="${esc(g.title)}"` : ""}>${g.rows.map((row) => rowOf(row, ed)).join("")}${last}</div>`;
}

/** Another place inside a section. */
const crumbs = ({ page, trail, words, section }) => {
  if (words || !trail.length) return "";
  const from = trail.length > 1 ? page.crumbs.at(-1)?.title : SECTIONS.find(([id]) => id === section)[1];
  return `<button class="up" data-up>${icon("back", 14, 2.2)}${esc(from ?? "Back")}</button>`;
};

/** An entry of a list can go, and change its place. */
function entry({ page, trail, words, frame }) {
  const e = page.entry;
  if (!e || words || !trail.length || frame.readOnly) return "";
  return `<div class="entry">${button("Move Up", "", `data-move="-1" ${e.index > 0 ? "" : "disabled"}`)}${button("Move Down", "", `data-move="1" ${e.index + 1 < e.count ? "" : "disabled"}`)}${button("Remove...", "danger", "data-gone")}</div>`;
}

// ---------------------------------------------------------------- the overview
function overview({ frame }) {
  const { newer } = frame;
  const real = frame.findings.filter((f) => f.level !== "advice"), tips = frame.findings.filter((f) => f.level === "advice");
  const row = (f, i) => `<div class="row"><span class="sign">${f.level === "advice" ? icon("about", 20, 1.7) : caution(20)}</span>${words(f.title, f.text)}
    ${f.get.length && !frame.readOnly ? button(f.get.length === 1 ? "Get It" : "Get Them", "low", `data-get="${esc(JSON.stringify(f.get))}"`) : ""}${f.fix && !frame.readOnly ? button(f.fix, "", `data-fix="${esc(f.id)}"`) : ""}${f.open.length ? `<button class="round" aria-label="Show ${esc(f.title)}" data-show="${path(f.open)}">${icon("next", 15, 2)}</button>` : ""}</div>`;
  const list = (rows) => (rows.length ? `<div class="group rows found">${rows.map(row).join("")}</div>` : "");
  const fact = (name, value) => `<div class="row fact"><span>${name}</span><span>${esc(value)}</span></div>`;
  const deed = (title, detail, label, act) => `<div class="row">${words(title, detail)}${button(label, "", `data-act="${act}"`)}</div>`;
  const many = real.length > NUMBERS.length ? `${real.length} things need` : NUMBERS[real.length - 1];
  return `${heading(real.length ? `${many} a look` : "No mistakes found", `Hackbook has read these startup files. It can say what is wrong with them, but not whether this PC will start.`)}
    ${frame.readOnly ? note("lock", "Only for looking", frame.readOnly) : ""}
    ${newer ? `<div class="group fresh"><span class="tile big">${icon("download", 20)}</span>${words(`OpenCore ${newer.to} is ready for these files`, `They have ${newer.from}. Your settings stay, and you can go back.`)}${button("Update...", "primary", 'data-act="opencore"')}</div>` : ""}
    ${list(real)}
    ${tips.length ? `<div class="over"><h3>Tips</h3></div>${list(tips)}` : ""}
    ${frame.updates && !frame.readOnly && !newer ? `<div class="group rows">${deed(`${count(frame.updates, "driver")} ${frame.updates === 1 ? "has" : "have"} a newer version`, "Hackbook gets them from GitHub. You can undo it.", frame.updates === 1 ? "Update" : "Update All", "updates")}</div>` : ""}
    <div class="over"><h3>In these files</h3></div>
    <div class="group rows">${fact("OpenCore", frame.version ?? newer?.from ?? "Another version")}${fact("Mac model", frame.model ?? "Not set")}${fact("Drivers", `${frame.drivers}${frame.updates ? `, and ${frame.updates} ${frame.updates === 1 ? "has" : "have"} a newer version` : ""}`)}</div>
    <div class="group rows">${deed("Earlier versions", "Hackbook keeps the files from before each save.", "Show...", "versions")}${deed("The files themselves", "In the file manager of this computer.", "Show Folder", "folder")}</div>`;
}

const numbers = ({ section, trail, words, frame, reveal, page }) => {
  if (words || !page.groups.some((g) => g.rows.some((row) => row.control.kind === "private"))) return "";
  const make = section === "mac" && !trail.length && !frame.readOnly;
  return `<div class="entry">${button(reveal ? "Hide Numbers" : "Show Numbers", "", 'data-act="reveal"')}${make ? button("Make New Numbers...", "", 'data-act="numbers"') : ""}</div>`;
};

// ---------------------------------------------------------------- sheets
/** Work that takes a moment and can be stopped. */
async function getting(app, title, work, body = "This takes a few seconds. Hackbook gets drivers from GitHub and checks each file.") {
  let failed = null, ended = false, job = null;
  await app.sheet({
    title,
    body,
    html: '<div class="meter wait"><i></i></div>',
    buttons: [{ label: "Stop", value: null }],
    mount(el, close) {
      job = shift(app, work).catch((error) => { failed = error; }).then(() => { ended = true; close(null); });
    },
  });
  // Stop, or the Escape key. Nothing else can happen until the driver is really not coming any more.
  if (!ended) {
    const stop = () => core.editor.stopGetting().catch(console.error);
    const again = setInterval(stop, 250);
    stop();
    await app.hold(job, "Stopping...").finally(() => clearInterval(again));
  }
  if (failed && !failed.stopped) throw failed;
}

/** A driver of our list, or a file from this computer. */
async function addDriver(app, list) {
  const offers = await core.editor.drivers(list);
  let chosen = null;
  const row = (o) => `<label class="row ${o.here ? "here" : ""}" data-words="${esc(`${o.name} ${o.note}`.toLowerCase())}">${radio("driver", o.file, false)}<span class="radio"></span><div><b>${esc(o.name)}<i>${esc(o.version)}</i></b><small>${esc([o.note, o.versions && `For ${o.versions}.`].filter(Boolean).join(" "))}</small></div>${o.here ? '<span class="fixed">In these files</span>' : ""}</label>`;
  const answer = await app.sheet({
    role: "dialog",
    wide: true,
    title: "Add a driver",
    body: offers.length ? "Hackbook gets these from GitHub, together with what they need to be complete." : "Hackbook has no drivers for this version of OpenCore. You can choose a file from this computer.",
    html: offers.length ? `<input type="text" class="filter" placeholder="Search, such as sound or Wi-Fi" aria-label="Search drivers" autocomplete="off" spellcheck="false">
      <div class="group pick offers" role="radiogroup" aria-labelledby="sheet-title">${offers.map(row).join("")}</div>` : "",
    buttons: [{ label: "Cancel", value: null }, { label: "Choose File...", value: "file" }, { label: "Add", kind: "primary", value: "get", disabled: true }],
    mount(el, close, api) {
      for (const input of el.querySelectorAll(".here input")) input.disabled = true;
      onPick(el, "driver", (file) => { chosen = file; api.enable("get", true); });
      el.querySelector(".filter")?.addEventListener("input", ({ target }) => {
        for (const r of el.querySelectorAll("[data-words]")) r.hidden = !target.value.toLowerCase().split(/\s+/).every((w) => r.dataset.words.includes(w));
      });
    },
  });
  if (answer === "file") return addFile(app, list);
  if (answer === "get" && chosen) await getting(app, `Getting ${offers.find((o) => o.file === chosen).name}`, () => core.editor.getDrivers([chosen]));
}
const addFile = (app, list) => shift(app, () => app.hold(core.editor.add(list)));

const KINDS = [["text", "Text"], ["data", "Bytes"], ["number", "Number"], ["switch", "Switch"]];
/** Asks for a name, and for a value also what it is. Null when the person cancels. */
async function askName(app, { title, body, label, example = "", kinds = false, start = "" }) {
  let name = start, kind = kinds ? "text" : "group";
  const answer = await app.sheet({
    role: "dialog",
    title,
    body,
    html: `<label class="word" for="name">${label}</label><input type="text" id="name" value="${esc(start)}" placeholder="${esc(example)}" autocomplete="off" spellcheck="false">
      ${kinds ? `<div class="seg kinds" role="group" aria-label="What it is">${KINDS.map(([id, words]) => `<button data-kind="${id}" aria-pressed="${id === kind}">${words}</button>`).join("")}</div>` : ""}`,
    buttons: [{ label: "Cancel", value: false }, { label: "Add", kind: "primary", value: true, disabled: !start }],
    cancel: false,
    mount(el, close, api) {
      el.querySelector("#name").addEventListener("input", ({ target }) => { name = target.value.trim(); api.enable(true, !!name); });
      for (const b of el.querySelectorAll("[data-kind]")) b.addEventListener("click", () => {
        kind = b.dataset.kind;
        for (const other of el.querySelectorAll("[data-kind]")) other.setAttribute("aria-pressed", other === b);
      });
    },
  });
  return answer ? { name, kind } : null;
}

async function add(app, what) {
  const { kind, path: at } = what, device = app.state.editor.section === "devices" && kind === "group";
  if (kind === "kext") return addDriver(app, "kexts");
  if (kind === "driver") return addDriver(app, "drivers");
  if (kind === "table" || kind === "tool") return addFile(app, `${kind}s`);
  if (kind === "entry") return edit(app, { do: "addEntry", path: at });
  if (kind === "word") {
    const line = await askName(app, { title: "Add a line", body: "", label: "Text" });
    return line && edit(app, { do: "addWord", path: at, text: line.name });
  }
  if (kind === "option") {
    const option = await askName(app, { title: "Add a start option", body: "Options tell macOS how to start. Some have a value after the sign =.", label: "Option", example: "-v or alcid=1" });
    if (!option) return;
    const cut = option.name.indexOf("=") + 1;
    return edit(app, { do: "option", word: cut ? option.name.slice(0, cut) : option.name, value: cut ? option.name.slice(cut) : "" });
  }
  const asked = await askName(app, device ? { title: "Add a device", body: "Each part of a PC has a path. Guides for your hardware show it.", label: "Path", example: "PciRoot(0x0)/Pci(0x2,0x0)" }
    : kind === "group" ? { title: "Add a group", body: "", label: "Name" } : { title: "Add a value", body: "", label: "Name", kinds: true });
  if (asked) return edit(app, { do: "addKey", path: at, key: asked.name, kind: asked.kind });
}

/** Several parts of one number. */
async function chooseBits(app, row) {
  const { bits, rest } = row.control, off = !!app.state.editor.frame.readOnly;
  const on = new Map(bits.map((b) => [b.bit, b.on]));
  if (!await app.sheet({
    role: "dialog",
    wide: true,
    title: row.title,
    body: `${row.note}${rest ? `\n\nSome parts have no name here (${rest}). They stay as they are.` : ""}`,
    html: `<div class="group pick offers">${bits.map((b) => `<label class="row"><input class="hidden" type="checkbox" value="${b.bit}" ${b.on ? "checked" : ""} ${off ? "disabled" : ""}><span class="tick">${icon("check", 11, 3.4)}</span><div><b>${esc(b.label)}</b></div></label>`).join("")}</div>`,
    buttons: off ? [{ label: "Done", kind: "primary", value: false }] : [{ label: "Cancel", value: false }, { label: "Use", kind: "primary", value: true }],
    cancel: false,
    mount: (el) => el.addEventListener("change", ({ target }) => on.set(Number(target.value), target.checked)),
  })) return;
  const changed = bits.filter((b) => on.get(b.bit) !== b.on);
  if (changed.length) await change(app, async () => { for (const b of changed) await core.editor.edit({ do: "bit", path: row.path, bit: b.bit, on: on.get(b.bit) }); });
}

async function newNumbers(app) {
  if (await app.sheet({
    title: "Make new serial numbers?",
    body: "Do this only if there are none yet, or if Apple's page for serial numbers already knows the ones you have. If macOS runs with the old ones, sign out of iMessage and FaceTime there first.",
    buttons: [{ label: "Cancel", kind: "primary", value: false }, { label: "Make New Numbers", value: true }],
    cancel: false,
  })) return edit(app, { do: "newNumbers" });
}

async function sure(app, title, body, act) {
  if (await app.sheet({ title, body, buttons: [{ label: "Cancel", value: false }, { label: "Remove", kind: "primary", value: true }], cancel: false })) return act();
}

// ---------------------------------------------------------------- save and go back
const CHECKS = {
  fine: () => note("shield", "OpenCore's own check found no mistakes", "It knows wrong settings, but not this PC."),
  problems: ({ count: n, lines }) => note("caution", `OpenCore's own check found ${count(n, "mistake")}`, lines.join("\n") || "It gave no details.", "lines-of"),
  unknown: ({ why }) => note("about", "OpenCore's own check was not possible", why),
};

export async function review(app) {
  await settle(app);
  const found = await queue(() => app.hold(core.editor.review(), "Checking the settings..."));
  if (!found.changes.length) return load(app, false);
  const bad = found.stops.length > 0 || found.check.state === "problems";
  const line = ({ title, place, before, after }) => `<div class="row"><div><b>${esc(title)}</b><small>${esc(place)}</small></div><span class="was">${before && after ? `${esc(before)} <span aria-label="is now">→</span> ${esc(after)}` : esc(after || "Removed")}</span></div>`;
  const yes = await app.sheet({
    role: "dialog",
    wide: true,
    title: `Save ${count(found.changes.length, "change")}?`,
    body: "Hackbook keeps the files from before, so you can go back.",
    html: `<div class="group changes" tabindex="0">${found.changes.map(line).join("")}</div>
      ${found.stops.length ? note("caution", "The PC will probably not start with these files", found.stops.join("\n"), "lines-of") : ""}${CHECKS[found.check.state](found.check)}`,
    buttons: bad ? [{ label: "Save Anyway", value: true }, { label: "Keep Editing", kind: "primary", value: false }] : [{ label: "Keep Editing", value: false }, { label: "Save", kind: "primary", value: true }],
    cancel: false,
  });
  if (!yes) return;
  await done(app, await queue(() => app.hold(core.editor.save(found.mark), "Saving...")));
}

/** After "Save" and after going back. */
async function done(app, { title, body, used }) {
  app.filesEdited(used);
  await visit(app, {});
  await app.sheet({ title, body, buttons: [{ label: "OK", kind: "primary", value: null }] });
}

// ---------------------------------------------------------------- a newer OpenCore
const WHERE = {
  own: "You get a new set of files. After that you put them on the USB stick, as before.",
  stick: "These files are on the USB stick. The drive with macOS keeps its old ones for now.",
  drive: "These files are on a drive of this PC. If macOS starts from them, have your USB stick ready first.",
};

/** Only the drivers, and then the person looks at the changes. */
export async function updateDrivers(app) {
  await getting(app, "Getting the drivers", () => core.editor.updateDrivers(null));
  await load(app, false);
  if (changes(app.state.editor)) await review(app);
}

export async function updateOpenCore(app) {
  await settle(app);
  const { frame } = app.state.editor, { newer, updates, newer_drivers: names, place } = frame;
  if (changes(app.state.editor)) return app.sheet({
    title: "Save your changes first",
    body: "There are changes in these files that are not saved yet. Save them or undo them, and then update OpenCore.",
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
  const row = (glyph, title, text) => `<div class="row"><span class="tile">${icon(glyph, 18)}</span>${words(title, text)}</div>`;
  const some = names.length > 4 ? `${names.slice(0, 3).join(", ")} and ${names.length - 3} more` : listing.format(names);
  if (!await app.sheet({
    wide: true,
    title: `Update OpenCore to ${newer.to}?`,
    body: WHERE[place],
    html: `<div class="group what">${row("download", `OpenCore ${newer.from} becomes ${newer.to}`, "Straight from its makers on GitHub, and checked.")}
      ${updates ? row("cpu", `${count(updates, "driver")} ${updates === 1 ? "gets" : "get"} a newer version`, `${some}. ${updates === 1 ? "It fits" : "They fit together"}.`) : ""}
      ${row("sliders", "Your settings stay as they are", "New settings get their usual values.")}
      ${newer.left.length ? row("about", "Some start drivers stay old", `Hackbook does not have ${listing.format(newer.left)}. macOS does not need them.`) : ""}</div>
      <p class="kept">${icon("check", 15, 2.4)}The version from before is kept.</p>`,
    buttons: [{ label: "Cancel", value: false }, { label: "Update", kind: "primary", value: true }],
    cancel: false,
  })) return;
  let done = null;
  await getting(app, `Updating OpenCore to ${newer.to}`, async () => { done = await core.editor.updateOpenCore(); }, "This takes about a minute. Hackbook checks every file after the download, and then the settings.");
  if (!done) return;
  if (!done.saved) {
    await app.sheet({
      title: "Look at the changes first",
      body: "Something in these files can stop the start, so Hackbook has not saved the update yet. It is in the editor now. You can repair the files first, save them anyway or undo the update.",
      buttons: [{ label: "OK", kind: "primary", value: null }],
    });
    return review(app);
  }
  app.filesEdited(done.saved.used);
  if (done.place === "own") return app.sheet({ title: `OpenCore ${done.to} is in your files`, body: done.saved.body, buttons: [{ label: "OK", kind: "primary", value: null }] });
  app.state.updated = done;
  app.go("updated");
}

const TRY = {
  stick: ["Try it from the stick first", "If it does not start, your drive still has the files that work.", "The drive with macOS still has the files from before."],
  folder: ["Copy it to a stick to try it", "These files are only in a folder, and no PC starts from there.", "The version from before is kept on this computer."],
  drive: ["Restart to try it", "macOS starts with the new OpenCore from now on.", "The version from before is kept on this computer."],
};
/** After the update of files on a drive. The editor stays open behind it. */
export const updated = {
  id: "updated",
  step: 5,
  cls: "came",
  area: "updates",
  title: ({ state }) => (state.mac ? "Updates" : "After Installing"),
  subtitle: ({ state: { updated: { to } } }) => `OpenCore ${to}`,
  status: ({ state: { updated: { place } } }) => TRY[place][2],
  tools: [],
  buttons: (app) => [
    ...(app.state.updated.before ? [{ label: "Undo the Update...", act: () => undoUpdate(app) }] : []),
    { label: "How to Restart...", kind: "primary", act: () => app.sheet({ title: "Restart when you are ready", body: app.state.updated.restart, buttons: [{ label: "Done", kind: "primary", value: null }] }) },
  ],
  view({ state: { updated: u, pc, home } }) {
    const [title, text] = TRY[u.place];
    return `<div class="split"><div class="stage">${u.place === "stick" ? usbStick("graphite") : tower(0.62, true, kindOf(pc ?? home))}<div class="caption">${dot("good", true)}<b>${esc(u.drive)}</b>OpenCore ${esc(u.to)}, checked after writing</div></div>
      <div class="side">${heading(title, text)}${lines(u.steps, 1)}${note("about", "You don't have to update", "If everything works, the old OpenCore is fine. Update it before you go to a new version of macOS.")}</div></div>`;
  },
};
async function undoUpdate(app) {
  const { updated: { before, from } } = app.state;
  if (!await app.sheet({
    title: `Go back to OpenCore ${from}?`,
    body: "The files from before the update come back. The new ones are kept too, under Earlier versions.",
    buttons: [{ label: "Cancel", value: false }, { label: "Go Back", kind: "primary", value: true }],
    cancel: false,
  })) return;
  const { title, body, used } = await app.hold(core.editor.restore(before), "Going back...");
  app.filesEdited(used);
  app.state.updated = null;
  app.replace(app.state.mac ? "updates" : "editor");
  await visit(app, {});
  await app.sheet({ title, body, buttons: [{ label: "OK", kind: "primary", value: null }] });
}

/** Asks for one of the earlier versions. Null when the person cancels. */
async function pickVersion(app, list, title, body) {
  let chosen = null;
  const about = (v) => [v.first && "The files before the first change", v.model].filter(Boolean).join(", ");
  const row = (v) => `<label class="row">${radio("version", v.id, false)}<span class="radio"></span><div><b>From ${esc(v.when)}</b>${about(v) ? `<small>${esc(about(v))}</small>` : ""}</div></label>`;
  const yes = await app.sheet({
    role: "dialog",
    title: list.length ? title : "There is no earlier version yet",
    body: list.length ? `${body}${list.some((v) => v.unsure) ? "\n\nHackbook can't tell this stick from another one with the same name. Look at the Mac model, and go back only if you are sure." : ""}` : "After your first save, the files from before are here.",
    html: list.length ? `<div class="group pick offers" role="radiogroup" aria-labelledby="sheet-title">${list.map(row).join("")}</div>` : "",
    buttons: list.length ? [{ label: "Cancel", value: false }, { label: "Go Back", kind: "primary", value: true, disabled: true }] : [{ label: "OK", kind: "primary", value: false }],
    cancel: false,
    mount: (el, close, api) => onPick(el, "version", (id) => { chosen = id; api.enable(true, true); }),
  });
  return yes ? chosen : null;
}

async function versions(app) {
  await settle(app);
  const list = await core.editor.versions(), dirty = changes(app.state.editor) > 0;
  const id = await pickVersion(app, list, "Go back to an earlier version", `The files that you have now are kept too.${dirty ? " Changes that are not saved yet are lost." : ""}`);
  if (id) await done(app, await queue(() => app.hold(core.editor.restore(id), "Going back...")));
}

/** True if the editor may close. */
export async function mayClose(app) {
  try {
    await settle(app);
  } catch (error) {
    await app.fail(error);
    return false;
  }
  const ed = app.state.editor;
  if (!ed || !changes(ed)) return true;
  const answer = await app.sheet({
    title: `Close without saving ${count(changes(ed), "change")}?`,
    body: "What you have changed since the last save is lost.",
    buttons: [{ label: "Don't Save", kind: "danger", value: "drop" }, { label: "Cancel", value: null }, { label: "Review and Save...", kind: "primary", value: "save" }],
  });
  if (answer === "save") await review(app);
  return answer === "drop";
}
async function close(app) {
  if (!await mayClose(app)) return;
  await core.editor.close();
  app.leaveEditor();
}

// ---------------------------------------------------------------- the ways in
export function openEditor(app, frame) {
  if (!frame) return;
  app.state.editor = begin(frame);
  app.go("editor");
}

/** The welcome page: files that Hackbook made, or any folder. Only one sheet, also after a double click. */
export const chooseFiles = single(async (app) => {
  const list = await core.editor.places();
  let chosen = list[0]?.id;
  const row = (own, i) => `<label class="row">${radio("own", own.id, !i)}<span class="radio"></span><div><b>${esc(own.title)}</b><small>${esc(own.sub)}</small></div></label>`;
  const answer = await app.sheet({
    role: "dialog",
    title: "Edit startup files",
    body: list.length ? "Choose files that Hackbook made, or a folder or USB stick with a folder named EFI." : "Choose a folder or USB stick with a folder named EFI. It can also come from another program.",
    html: list.length ? `<div class="group pick offers" role="radiogroup" aria-labelledby="sheet-title">${list.map(row).join("")}</div>` : "",
    buttons: [{ label: "Cancel", value: null }, { label: "Choose Folder...", value: "folder", kind: list.length ? "" : "primary" }, ...(list.length ? [{ label: "Open", kind: "primary", value: "own" }] : [])],
    mount: (el) => onPick(el, "own", (id) => { chosen = id; }),
  });
  if (answer === "own") return openEditor(app, await app.hold(core.editor.openOwn(chosen)));
  const opened = answer && await app.hold(core.editor.openFolder());
  if (!opened?.broken) return openEditor(app, opened?.frame);
  const { title, body, versions: earlier } = opened.broken;
  const id = await pickVersion(app, earlier, title, `${body} It has earlier versions of these files, and can put one of them back.`);
  if (id) openEditor(app, await app.hold(core.editor.repair(id), "Going back..."));
});

/** The files of the chosen version and drive. */
export async function editMade(app) {
  const { pc, release, drive } = app.state;
  // Changing files needs no drive. If the one that they were made for is gone, the core knows them only as the last files.
  const lastOnes = async () => {
    const last = await core.lastFiles(pc.id);
    return last?.release === release ? core.editor.openOwn(last.id) : null;
  };
  const frame = await app.hold(drive ? core.editor.openMade(pc.id, release, drive) : lastOnes());
  if (frame) openEditor(app, frame);
  else await app.filesGone();
}

// ---------------------------------------------------------------- the page
const rowAt = (ed, node) => {
  const at = node.closest("[data-path]"), same = (row) => JSON.stringify(row.path) === at.dataset.path && (row.option ?? "") === (at.dataset.option ?? "");
  return at && ed.page.groups.flatMap((g) => g.rows).find(same);
};

const ACTS = {
  versions,
  opencore: updateOpenCore,
  folder: () => core.editor.show(),
  updates: (app) => getting(app, "Getting newer drivers", () => core.editor.updateDrivers(null)),
  reveal: (app) => visit(app, { reveal: !app.state.editor.reveal }),
  numbers: newNumbers,
};

function click(app, target, again) {
  const ed = app.state.editor, on = (name) => target.closest(`[data-${name}]`)?.dataset;
  const to = (place) => visit(app, { trail: [...ed.trail, place], words: "" });
  let hit;
  // What moves can be pressed again and again.
  if ((hit = on("move"))) {
    const way = Number(hit.move);
    return shift(app, async () => {
      const at = ed.trail.at(-1), next = at.at(-1) + way;
      if (next < 0 || next >= (ed.page.entry?.count ?? 0)) return;
      await core.editor.edit({ do: "move", path: at, to: next });
      ed.trail[ed.trail.length - 1] = [...at.slice(0, -1), next];
    });
  }
  // The second click of a double click, or a press on rows that are not up to date.
  if (ed.moving || (again && (performance.now() - ed.movedAt < 400 || on("remove") || on("go")))) return null;
  if ((hit = on("act"))) return ACTS[hit.act](app);
  if ((hit = on("fix"))) {
    const { fix: id } = hit, place = ed.frame.findings.find((f) => f.id === id)?.open;
    const fixed = shift(app, () => core.editor.edit({ do: "fix", id }));
    // What was added to a list is switched off, so the person sees it there.
    const isHere = () => place && app.state.editor === ed && ed.section === "overview" && !ed.words;
    return id.startsWith("extra:") ? fixed.then(() => (isHere() ? visit(app, { section: "all", trail: [place] }) : null)) : fixed;
  }
  if ((hit = on("get"))) return getting(app, "Getting what is missing", () => core.editor.getDrivers(JSON.parse(hit.get)));
  if ((hit = on("show"))) return visit(app, { section: "all", trail: [JSON.parse(hit.show)] });
  if (on("up")) return visit(app, { trail: ed.trail.slice(0, -1) });
  if ((hit = on("add"))) return add(app, ed.page.groups[hit.add].add);
  if ((hit = on("drop"))) {
    const g = ed.page.groups[hit.drop];
    return sure(app, `Remove ${g.title}?`, "Everything that is set for it goes too. You can undo this.", () => shift(app, () => core.editor.edit({ do: "remove", path: g.remove })));
  }
  if (on("gone")) {
    const at = ed.trail.at(-1);
    return sure(app, `Remove ${ed.page.title}?`, "If it has files, they go too. You can undo this.", () => shift(app, async () => {
      await core.editor.edit({ do: "remove", path: at });
      ed.trail.pop();
    }).then(() => app.redraw(true)));
  }
  const row = target.closest("[data-path]") && rowAt(ed, target);
  if (!row) return null;
  if (on("switch")) return edit(app, row.option ? { do: "option", word: row.option, value: row.control.on ? null : "" } : { do: "set", path: row.path, to: !row.control.on });
  if (on("bits")) return chooseBits(app, row);
  if (on("usual")) return edit(app, { do: "addUsual", path: row.path });
  if (on("update")) return getting(app, `Getting ${row.title}`, () => core.editor.updateDrivers(row.key));
  if (on("remove")) return shift(app, () => core.editor.edit({ do: "remove", path: row.path }));
  // The whole row opens, but not a control in it.
  if (row.open && !target.closest("input, select, .switch, .popup")) return to(row.open);
  return null;
}

/** A value that was typed or chosen. */
function send(app, target) {
  const ed = app.state.editor, row = rowAt(ed, target);
  // The same value again, for example when the field loses the focus after Return.
  if (!row) return null;
  if (target.matches("[data-set]") && (target.value === target.getAttribute("value") || target.value === target.dataset.sent)) {
    if (!ed.sending) ed.typing = false;
    app.guard(changes(ed) > 0 || ed.typing);
    return app.refresh();
  }
  target.dataset.sent = target.value;
  const { value } = target;
  const what = row.option ? { do: "option", word: row.option, value: value.trim() || null } : { do: "set", path: row.path, to: value };
  // Until the answer is there it counts as typed. Otherwise a press on "Review and Save..." would find nothing to save.
  ed.sending = (ed.sending ?? 0) + 1;
  return change(app, () => core.editor.edit(what).finally(() => { ed.typing = --ed.sending > 0; }));
}

const go = (app, section) => {
  const search = document.querySelector("#sidebar .search input");
  if (search) search.value = "";
  return visit(app, { section, trail: [], words: "" });
};
const undo = (app) => changesAllowed(app) && shift(app, core.editor.undo), redo = (app) => changesAllowed(app) && shift(app, core.editor.redo);
const changesAllowed = (app) => !app.state.editor.frame.readOnly;
const up = (app) => { const { trail, words } = app.state.editor; return words ? go(app, app.state.editor.section) : trail.length && visit(app, { trail: trail.slice(0, -1) }); };

export const editor = {
  id: "editor",
  step: -1,
  cls: "editor",
  title: ({ state: { editor: ed } }) => (ed.words ? "Search" : ed.page?.title ?? "Overview"),
  subtitle: ({ state: { editor: { frame } } }) => (frame.version ?? frame.newer ? `OpenCore ${frame.version ?? frame.newer.from}` : "OpenCore, another version"),
  status: ({ state: { editor: ed } }) => (ed.frame.readOnly ? "These files can only be looked at." : changes(ed) ? `${count(changes(ed), "change is", "changes are")} not saved yet.` : "Nothing is changed until you save."),
  buttons: (app) => [{ label: "Review and Save...", kind: "primary", disabled: !(changes(app.state.editor) || app.state.editor.typing), act: () => review(app) }],
  view({ state: { editor: ed } }) {
    if (!ed.page) return overview(ed);
    const { page } = ed;
    return `${crumbs(ed)}${ed.words ? heading(`Results for “${ed.words}”`, page.note) : `<div class="head"><h2>${esc(page.title)}</h2>${page.note ? `<p>${esc(page.note)}</p>` : ""}</div>`}
      ${page.groups.map((g, i) => groupOf(g, i, ed)).join("")}${numbers(ed)}${entry(ed)}`;
  },
  mount(el, app) {
    const run = (work) => Promise.resolve(work).catch(app.fail);
    el.addEventListener("click", (e) => run(click(app, e.target, e.detail > 1)));
    el.addEventListener("change", (e) => { if (e.target.matches("[data-set], [data-choice]")) run(send(app, e.target)); });
    el.addEventListener("input", (e) => {
      if (!e.target.matches("[data-set]") || app.state.editor.typing) return;
      app.state.editor.typing = true;
      app.guard(true);
      app.refresh();
    });
    el.addEventListener("keydown", (e) => {
      if (!e.target.matches(".field")) return;
      if (e.key === "Enter") {
        e.preventDefault();
        run(send(app, e.target));
        e.target.select();
      }
      if (e.key === "Escape") {
        e.target.value = e.target.getAttribute("value");
        app.state.editor.typing = false;
        app.guard(changes(app.state.editor) > 0);
        app.refresh();
      }
    });
  },

  // ---------------------------------------------------------------- its own bars and keys
  sidebar({ state: { editor: { frame, section, words: searched } } }) {
    const wrong = frame.findings.filter((f) => f.level !== "advice").length;
    return `<div class="file">${icon("doc", 22, 1.6)}<div><b>${esc(frame.title)}</b><small>${esc(frame.sub)}</small></div></div>
      <div class="search">${icon("search", 15, 1.9)}<input type="text" placeholder="Search all settings" aria-label="Search all settings" autocomplete="off" spellcheck="false"></div>
      ${SECTIONS.map(([id, label, glyph]) => `<button data-do="section ${id}" ${id === section && !searched ? 'aria-current="page"' : ""}>${icon(glyph, 18, 1.8)}${label}${id === "overview" && wrong ? `<span class="many" aria-label="${count(wrong, "mistake")}">${wrong}</span>` : ""}</button>`).join("")}
      <div class="end"><button class="quiet" data-do="close">${icon("back", 17, 1.9)}Close the Editor</button></div>`;
  },
  toolbar(app, tool) {
    const { frame, page, words: searched, trail } = app.state.editor, first = page?.groups[0]?.add;
    const plus = !searched && !trail.length && !frame.readOnly && ["kext", "table"].includes(first?.kind);
    return { left: tool("undo", "Undo", "undo", !frame.canUndo) + tool("redo", "Redo", "redo", !frame.canRedo), right: plus ? tool("plus", ADDS[first.kind].replace("...", ""), "add") : "" };
  },
  press(app, name) {
    const [act, what] = name.split(" ");
    return { section: () => go(app, what), close: () => close(app), undo: () => undo(app), redo: () => redo(app), plus: () => add(app, app.state.editor.page.groups[0].add) }[act]?.();
  },
  back: up,
  keys: (app, k, shift) => ({ z: () => (shift ? redo(app) : undo(app)), y: () => redo(app), f: () => document.querySelector("#sidebar .search input")?.focus(), s: () => (changes(app.state.editor) || app.state.editor.typing) && review(app) })[k],
  /** The search field in the sidebar. */
  search(app, text) {
    clearTimeout(editor.later);
    editor.later = setTimeout(() => {
      const ed = app.state.editor;
      if (ed && ed.words !== text.trim()) visit(app, { words: text.trim() }).catch(app.fail);
    }, 160);
  },
};

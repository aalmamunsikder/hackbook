// The welcome page, and the check with its result.
import * as core from "../core.js";
import { esc, icon, caution, heading, listing, note, button, dot, radio, AREAS, allLit, kindOf, tower, lightUp, mark, spinFans } from "../parts.js";
import { showNotes } from "../sheets.js";
import { chooseFiles } from "./editor.js";
import { findOut } from "./return.js";

const POINTS = [
  ["eye", "Checking changes nothing", "Hackbook only reads what is inside this PC."],
  ["usb", "Have a USB stick and a network cable", "A stick of 4 GB to 256 GB. Hackbook asks before erasing it."],
  ["shield", "Back up your files first", "Copy anything important to another drive or to the cloud."],
  ["drive", "Use a separate drive for macOS if you can", "Windows stays as it is, and you have an easy way back."],
];

/** What does not work on this system or in this version, before anything is pressed. */
function hint({ sample, system }) {
  if (sample) return "";
  if (system.note) return note("caution", system.note.title, system.note.body);
  return system.limit ? note("about", system.limit.title, system.limit.body) : "";
}
/** The stick is left out while this version can't make one. */
const points = (app) => POINTS.filter(([glyph]) => (glyph !== "eye" || app.canCheck()) && (glyph !== "usb" || !filesOnly(app.state)));
/** The demo has no files. */
const canEdit = ({ sample }) => !sample;
const filesOnly = ({ sample, system }) => !sample && !!system.limit;

export const welcome = {
  id: "welcome",
  step: 0,
  title: "Hackbook",
  subtitle: "",
  status: "",
  tools: [],
  buttons: [],
  view: (app) => `
    <div class="stage">${tower(0.68)}</div>
    <div class="words">
      <img src="art/icon.webp" alt="">
      <h2>Set up macOS on this PC</h2>
      <p>${filesOnly(app.state) ? "Hackbook checks your hardware and prepares the startup files for macOS." : "Hackbook checks your hardware, prepares the startup files and makes a USB stick to install from."}</p>
      <div class="points">${points(app).map(([glyph, title, text]) => `<div>${icon(glyph, 24)}<b>${title}</b><span>${text}</span></div>`).join("")}</div>
      <p class="legal">Apple's licence allows macOS only on Apple computers, so going ahead is your decision. Hackbook is not connected to Apple.</p>
      ${hint(app.state)}
      ${canEdit(app.state) ? `<p class="edit">${app.newer ? `Hackbook ${esc(app.newer)} is available. <button class="link" data-news>Get It...</button><br>` : ""}Do you have startup files already? <button class="link" data-edit>Edit Startup Files...</button><br>Did macOS stop at the start? <button class="link" data-why>Find Out Why...</button></p>` : ""}
      <div class="go">${app.canCheck() ? button("Open a Report...", "", "data-open") + button("Check This PC", "primary", "data-check") : button("Open a Report...", "primary", "data-open")}</div>
    </div>`,
  mount(el, app) {
    el.querySelector("[data-open]").addEventListener("click", () => app.openReport());
    el.querySelector("[data-edit]")?.addEventListener("click", () => chooseFiles(app).catch(app.fail));
    el.querySelector("[data-why]")?.addEventListener("click", () => findOut(app).catch(app.fail));
    el.querySelector("[data-news]")?.addEventListener("click", () => core.showNewerVersion().catch(app.fail));
    // On a slow PC this takes a few seconds.
    el.querySelector("[data-check]")?.addEventListener("click", async ({ currentTarget: b }) => {
      b.textContent = "Checking...";
      await app.checkAgain();
      b.textContent = "Check This PC";
    });
  },
};

// ---------------------------------------------------------------- check
const COUNT = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven"];

function readySentence(parts) {
  const good = parts.filter((p) => p.tone === "good").length;
  const rest = parts.filter((p) => p.tone === "care" || p.tone === "bad");
  const many = rest[0]?.kind === "drive";
  const works = good === 1 ? "One part works fully" : `${COUNT[good]} parts work fully`;
  let first = `${works}.`;
  if (good === parts.length) first = `All ${COUNT[good].toLowerCase()} parts work fully.`;
  else if (rest.length > 1) first = `${works} and ${COUNT[rest.length].toLowerCase()} do not.`;
  else if (rest[0]?.tone === "care") first = `${works}. ${rest[0].title} ${many ? "have" : "has"} limits.`;
  else if (rest[0]) first = `${works}. ${rest[0].title} ${many ? "do" : "does"} not work.`;
  return `${first} Select a part to read more.`;
}

/** Title and sentence at the top. */
function words({ checked, opened, pc }) {
  if (!checked) return ["Checking this PC", "This takes a few seconds."];
  const which = opened ? "That PC" : "This PC";
  if (pc.words) return [pc.words.title, pc.words.body];
  if (pc.verdict === "blocked") return ["macOS can't use this graphics card", `It is the only part that stops ${opened ? "that" : "this"} PC.`];
  if (pc.verdict === "onechange") return [`${which} can run macOS after one change`, "You make the change later. Hackbook shows you how."];
  return [`${which} can run macOS`, readySentence(pc.report.parts)];
}

const pick = (p, i, on) => radio("part", i, on, `${p.title}, ${p.model}, ${p.answer}`);

const GLYPH = { sleep: "moon" };
/** `phase` is "wait", "now", "new" (just found) or "done". */
function row(p, i, phase, extra = "") {
  const found = phase === "new" || phase === "done";
  const answer = found ? `${esc(p.answer)}${p.doubt ? `<span role="img" aria-label="The number of cores may be wrong">${caution(16)}</span>` : p.tone === "plain" ? "" : dot(p.tone)}` : phase === "now" ? '<span class="spin"></span>' : "";
  return `<label class="row ${phase === "wait" ? "wait" : ""}"><span class="tile">${icon(GLYPH[p.kind] ?? p.kind, 18)}${extra}</span>
    <div><b>${esc(p.title)}</b><small>${found ? esc(p.model) : phase === "now" ? "Checking" : "Waiting"}</small></div>
    <span class="answer ${found ? p.tone : ""} ${phase === "new" ? "new" : ""}">${answer}</span></label>`;
}

/** The rows of the list. The number of cores that the person told us stays visible. The last row has what will not work. */
function rowsOf({ report, missing, cores }) {
  const parts = cores ? report.parts.map((p) => (p.kind === "cpu" ? { ...p, model: `${p.model}, ${cores.text}`, doubt: !!cores.doubt, note: { ...p.note, caution: p.note.caution || !!cores.doubt } } : p)) : report.parts;
  if (!missing) return parts;
  const names = listing.format(missing.names);
  return [...parts, { kind: "more", title: "Other parts", model: names[0].toUpperCase() + names.slice(1), answer: missing.answer, tone: missing.answer === "Will not work" ? "bad" : "care", note: { ...missing, caution: false } }];
}

/** The notes about graphics have the button for the choice, if there is one. */
const partNote = ({ kind, note: n }, { displays }, cls) => {
  const html = note(n.caution ? "caution" : "about", n.title, n.body, cls);
  return displays?.length && ["gpu", "more"].includes(kind) ? html.replace("</p>", ` <button class="link" data-display>Choose Graphics...</button></p>`) : html;
};
const selected = ({ part, pc }) => (rowsOf(pc)[part] ? part : pc.focus);
const blocked = ({ state }) => state.pc.verdict === "blocked";

/** Notes about the PC come once, before the first decision. */
export async function goOn(app) {
  const { state } = app;
  if (state.pc.notes.length && !state.noted && !(state.noted = await showNotes(app, state.pc.notes))) return;
  app.go(state.agreed ? "choose" : "terms");
}

export const check = {
  id: "check",
  step: 0,
  /** Tight if a long text or one more row needs room. */
  cls({ state: { pc } }) {
    const long = pc.words?.body.length ?? 0, rows = rowsOf(pc);
    return `check ${rows.length > 6 || long > 160 || rows.some((p) => p.note?.body.length > 260) ? "tight" : ""} ${long > 320 ? "tighter" : ""}`;
  },
  title: "Check",
  subtitle: ({ state }) => (!state.checked ? "Looking at your hardware" : state.opened ? "From a saved report" : "Finished just now"),
  status(app) {
    if (!app.state.checked) return "Nothing on this PC is changed.";
    if (blocked(app)) return "Nothing on this PC was changed.";
    const { last, pc: { report, verdict } } = app.state;
    if (last) return `You made startup files for macOS ${last.name} ${last.made}.`;
    return `${report.parts.length} parts checked${verdict === "onechange" ? ", 1 change to make later" : ""}`;
  },
  tools: ({ state }) => (!state.checked ? [] : state.opened ? ["share"] : ["again", "share"]),
  buttons(app) {
    if (!app.state.checked) return [
      { label: "Cancel", act: () => app.go("welcome") },
      { label: "Continue", kind: "primary", disabled: true },
    ];
    const { asks_cores: cores, cores: told } = app.state.pc;
    const enter = (kind) => (cores || told ? [{ label: cores ? "Enter Cores..." : "Change Cores...", kind, act: app.tellCores }] : []);
    if (blocked(app) && cores) return [
      { label: "Back", act: () => app.back() },
      { label: "Save Report...", act: () => app.saveReport() },
      ...enter("primary"),
    ];
    if (blocked(app) && app.state.opened) return [
      ...enter(""),
      { label: "Back", act: () => app.back() },
      app.canCheck() ? { label: "Check This PC", kind: "primary", act: () => app.checkAgain() } : { label: "Open a Report...", kind: "primary", act: () => app.openReport() },
    ];
    if (blocked(app)) return [
      ...enter(""),
      { label: "Save Report...", act: () => app.saveReport() },
      { label: "Check Again", kind: "primary", act: () => app.checkAgain() },
    ];
    return [
      ...(app.state.last ? [{ label: "Open Last Files", act: app.openLast }] : []),
      ...enter(""),
      { label: "Back", act: () => app.back() },
      { label: "Continue", kind: "primary", act: () => goOn(app) },
    ];
  },
  view({ state }) {
    const parts = rowsOf(state.pc), done = state.checked, now = selected(state);
    const meter = done ? '<div class="meter gone" aria-hidden="true"><i></i></div>'
      : '<div class="meter" role="progressbar" aria-label="Checking this PC" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><i></i></div>';
    return `<div class="split">
      <div class="stage">${tower(0.7, done, kindOf(state.pc))}</div>
      <div class="side">${heading(...words(state))}${meter}
        <div class="group parts ${done ? "done" : ""}" role="${done ? "radiogroup" : "group"}" aria-label="Parts">
          ${parts.map((p, i) => row(p, i, done ? "done" : "wait", done ? pick(p, i, i === now) : "")).join("")}
        </div>${done ? partNote(parts[now], state.pc) : ""}
      </div></div>`;
  },
  mount(el, app) {
    const { state } = app, parts = rowsOf(state.pc);
    const $ = (s) => el.querySelector(s);
    const list = $(".parts"), meter = $(".meter"), bar = $(".meter i");
    const outline = (i) => mark(el, AREAS[parts[i].kind], parts[i].tone);
    const show = (i, phase) => { list.children[i].outerHTML = row(parts[i], i, phase); };
    let timer;
    // The arrow keys should work at once, without a click in the list first.
    const focusList = () => { if (document.activeElement?.id === "page") list.querySelector(":checked").focus({ preventScroll: true }); };

    el.addEventListener("click", (e) => { if (e.target.closest("[data-display]")) app.tellDisplay(); });
    list.addEventListener("change", (e) => {
      const i = state.part = Number(e.target.value), n = parts[i].note;
      outline(i);
      $(".note").outerHTML = partNote(parts[i], state.pc);
      app.say(`${n.title}. ${n.body}`);
    });

    const look = (i) => {
      const time = 450 + Math.random() * 200;
      show(i, "now");
      mark(el, AREAS[parts[i].kind]);
      bar.style.transitionDuration = `${time}ms`;
      bar.style.setProperty("--part", (i + 1) / parts.length);
      timer = setTimeout(() => {
        const { kind } = parts[i];
        lightUp(el, kind === "cpu" ? ["cpu", "ram"] : AREAS[kind] ?? []);
        show(i, "new");
        meter.setAttribute("aria-valuenow", Math.round(((i + 1) / parts.length) * 100));
        if (i + 1 < parts.length) look(i + 1);
        else timer = setTimeout(finish, 350);
      }, time);
    };

    const finish = () => {
      state.checked = true;
      const now = state.part = state.pc.focus;
      const [title, sentence] = words(state);
      $(".head h2").textContent = title;
      $(".head p").textContent = sentence;
      meter.classList.add("gone");
      meter.removeAttribute("role");
      meter.setAttribute("aria-hidden", "true");
      allLit(el);
      spinFans(el, false);
      list.querySelectorAll(".tile").forEach((t, i) => t.insertAdjacentHTML("beforeend", pick(parts[i], i, i === now)));
      list.classList.add("done");
      list.setAttribute("role", "radiogroup");
      outline(now);
      $(".side").insertAdjacentHTML("beforeend", partNote(parts[now], state.pc, "new"));
      focusList();
      app.refresh();
      app.say(`${title}. ${sentence} ${state.pc.missing?.body ?? ""}`);
      app.findLast();
    };

    if (state.checked) {
      outline(selected(state));
      focusList();
      app.findLast();
    }
    else {
      spinFans(el, true);
      timer = setTimeout(look, 300, 0);
    }
    return () => clearTimeout(timer);
  },
};

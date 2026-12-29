// Dialogs inside the window: the general sheet, Settings and Help.
import { esc, button, folds, icon, note, onPick, radio, single, words } from "./parts.js";
import * as core from "./core.js";
import { openTell } from "./tell.js";

const TABBABLE = "button:not(:disabled), input:not(:disabled), select, textarea, summary, [tabindex='0']";

export function createSheets(app) {
  const layer = document.getElementById("sheet"), behind = document.getElementById("app");
  let current = null;                 // {panel, cancel} of the open sheet
  let queue = Promise.resolve();      // a second sheet waits for the first
  layer.setAttribute("data-tauri-drag-region", "");   // the window can be moved while a sheet is open

  // The second click of a double click on a button here must not reach what was behind the sheet. Keys have detail 0.
  let closedAt = -1000;
  behind.addEventListener("click", (e) => {
    if (!e.detail || performance.now() - closedAt > 350) return;
    e.preventDefault();
    e.stopPropagation();
  }, true);

  const sheet = (options) => {
    const answer = queue.then(() => open(options));
    queue = answer.catch(() => {});
    return answer;
  };

  function open({ icon, picture = "", title, body, html = "", wide, buttons, cancel = null, mount, role = "alertdialog" }) {
    return new Promise((resolve, reject) => {
      const from = document.activeElement;
      layer.innerHTML = `<div class="panel ${wide ? "wide-panel" : ""}" role="${role}" aria-modal="true" aria-labelledby="sheet-title" ${body ? 'aria-describedby="sheet-body"' : ""} tabindex="-1">
        ${icon ? '<img class="icon" src="art/icon.webp" alt="">' : ""}${picture}
        <h2 id="sheet-title">${esc(title)}</h2>${body ? `<p id="sheet-body">${esc(body)}</p>` : ""}${html}
        <div class="buttons">${buttons.map((b, i) => button(b.label, b.kind, `data-answer="${i}" ${b.disabled ? "disabled" : ""}`)).join("")}</div></div>`;
      const panel = layer.firstElementChild;
      const find = (value) => panel.querySelector(`[data-answer="${buttons.findIndex((b) => b.value === value)}"]`);

      const close = (value) => {
        if (current?.panel !== panel) return;
        current = null;
        closedAt = performance.now();
        layer.classList.remove("open");
        layer.innerHTML = "";
        behind.inert = false;
        const usable = from?.isConnected && from !== document.body && !from.disabled;
        (usable ? from : document.getElementById("page")).focus({ preventScroll: true });
        resolve(value);
      };
      const openedAt = performance.now();
      panel.addEventListener("click", (e) => {
        const b = e.target.closest("[data-answer]");
        // The second click of a double click must not answer the next question. Keys have detail 0.
        if (b && !(e.detail && performance.now() - openedAt < 350)) close(buttons[b.dataset.answer].value);
      });

      // As long as no button works, there is nothing to answer yet.
      current = { panel, cancel: () => panel.querySelector("[data-answer]:not(:disabled)") && close(cancel) };
      behind.inert = true;
      layer.classList.add("open");
      panel.style.outline = "none";
      (panel.querySelector('input[type="text"]') ?? panel.querySelector(".btn.primary:not(:disabled)") ?? panel.querySelector(".btn") ?? panel).focus({ preventScroll: true });
      try {
        mount?.(panel, close, { enable: (value, on) => { find(value).disabled = !on; } });
      } catch (error) {
        close(cancel);
        reject(error);
      }
    });
  }

  /** Keeps the keyboard inside the open sheet. Returns false when there is none. */
  function keydown(e) {
    if (!current) return false;
    const { panel, cancel } = current, at = document.activeElement;
    if (e.key === "Escape") {
      e.preventDefault();
      cancel();
    } else if (e.key === "Enter" && !e.defaultPrevented) {
      if (e.repeat) e.preventDefault();
      else if (!at.closest("button, summary, select, textarea")) {
        e.preventDefault();
        panel.querySelector(".btn.primary:not(:disabled)")?.click();
      }
    } else if (e.key === "Tab") {
      const all = [...panel.querySelectorAll(TABBABLE)];
      const edge = e.shiftKey ? all[0] : all.at(-1);
      if (panel.contains(at) && at !== panel && at !== edge) return true;
      e.preventDefault();
      (e.shiftKey ? all.at(-1) : all[0])?.focus();
    }
    return true;
  }

  // A press beside a control must not take the focus out of the sheet.
  layer.addEventListener("mousedown", (e) => { if (!e.target.closest("button, input, label, summary")) e.preventDefault(); });

  function fail(error) {
    console.error(error);
    return sheet({
      title: error?.title ?? "Something went wrong",
      body: typeof error === "string" ? error : error?.body ?? "Please try again. If it happens again, close Hackbook and open it again.",
      buttons: [{ label: "OK", kind: "primary", value: null }],
    });
  }

  return { sheet, fail, keydown, dismiss: () => current?.cancel() };
}

const LOOKS = [["system", "System"], ["light", "Light"], ["dark", "Dark"]];
const SAMPLES = [
  ["ready", "Everything works", "Core i5, Radeon RX 6600"],
  ["change", "One change needed", "The drives are in RAID mode"],
  ["blocked", "Not supported", "Radeon RX 7600, no macOS driver"],
];

/** Asks before external drives are shown. The switch in the settings and the button on the page with the sticks lead here. */
export async function allowExternal(app) {
  if (await app.sheet({
    title: "Show external hard drives and SSDs?",
    body: "They often hold backups. If you choose one for the installer, everything on it is erased, on all its partitions. The installer needs at most 17 GB, or 36 GB with all of macOS on it, and the rest of the drive stays empty.\n\nThe drives inside this PC stay hidden.",
    buttons: [{ label: "Cancel", value: false }, { label: "Show Them", kind: "primary", value: true }],
    cancel: false,
  })) app.setExternal(true);
}

const setting = (title, detail, act, label, off) => `<div class="row">${words(title, detail)}${button(label, "", `data-act="${act}" ${off ? "disabled" : ""}`)}</div>`;

/** What is kept on this computer. `kept` is null if nobody could tell. */
const onThisPc = (app, kept) => (kept ? `<h3>On this PC</h3>
  <div class="group settings">
    ${setting(kept.downloads ? `Downloads, ${kept.downloads}` : "Downloads", kept.busy ? "Hackbook is using them right now." : kept.downloads ? "Hackbook gets them again when it needs them." : "There are none to delete.", "downloads", "Delete...", app.locked() || kept.busy || !kept.downloads)}
    ${setting("Startup files", kept.files ? "They hold serial numbers, so don't share them." : "You have not made any yet.", "files", "Open Folder", !kept.files)}
    ${setting("Serial number", kept.serial ? "Only if Apple's page already knows the one you have." : "Check this PC first.", "serial", "Make New...", app.locked() || !kept.serial)}
  </div>` : "");

const AGENTS = {
  claude: ["Claude", "art/brands/claude.svg", [
    ["Claude Code", "Enter this in a terminal.", "claude_code"],
    ["Claude app", "Open Settings, Developer, Edit Config, and add this. Then start the app again.", "json"]]],
  chatgpt: ["ChatGPT", "art/brands/chatgpt.png", [
    ["ChatGPT app", "Open Settings, MCP servers, Add server. Choose STDIO, name it hackbook and enter this command. It can't work on the ChatGPT website.", "command"],
    ["Codex", "Or enter this in a terminal. It counts for the ChatGPT app too.", "codex"]]],
  opencode: ["OpenCode", null, [
    ["In a terminal", "Enter this. It counts for the OpenCode app too. Then start OpenCode again.", "opencode"],
    ["Only the app", "Add this to the file .config/opencode/opencode.json in your home folder.", "opencode_json"]]],
  others: ["Other agents", null, [
    ["In its settings", "Look for MCP servers and add a local one (STDIO) with this command. If the agent has no MCP but can use a terminal, tell it to run the program with --help.", "command"],
    ["In its settings file", "Many agents keep their MCP servers in a JSON file. Add this to it, and start the agent again.", "json"]]],
};

/** How Claude, ChatGPT, OpenCode and other agents get to the same tools that this window uses. */
export async function connectAgent(app) {
  const texts = await core.forAgents().catch(() => null), { mac } = app.state;
  const steps = (id, list) => `<div class="part" id="how-${id}">${list.map(([title, how, key]) => `<h3 id="${id}-${key}">${title}</h3><p class="how">${how}</p>
    <div class="command"><code tabindex="0" aria-labelledby="${id}-${key}">${esc(texts[key])}</code>${button("Copy", "", `data-copy aria-describedby="${id}-${key}"`)}</div>`).join("")}</div>`;
  await app.sheet({
    role: "dialog",
    wide: true,
    title: "Connect an AI Agent",
    body: mac
      ? "It can look at this hackintosh, find out why something does not work and repair it, and say which updates fit. It is told to show you every change first, and you can always go back."
      : "It can check this PC, read the start logs, and build or repair startup files. It is told to show you every change first, and you can always go back.",
    html: (texts?.passing
      ? note("caution", "Move Hackbook to Applications first", "It runs from a place where an agent can't find it later. Quit Hackbook, drag it into the folder Applications in the Finder, and open it there. Then come back here.")
      : texts
      ? `<div class="agents" role="radiogroup" aria-label="Your AI agent">${Object.entries(AGENTS).map(([id, [name, logo]], i) => `<label>${radio("agent", id, !i, name)}<span>${logo ? `<img src="${logo}" alt="">` : ""}<b ${logo ? "hidden" : ""}>${name}</b></span></label>`).join("")}</div>
        <div class="parts">${Object.entries(AGENTS).map(([id, [, , list]]) => steps(id, list)).join("")}</div>`
      : note("caution", "The program for agents is missing", "It is called hackbook-cli and belongs in the same folder as Hackbook. Install Hackbook again to get it back."))
      + `<div class="safe">${icon("shield", 18, 1.8)}${mac ? "Hackbook never lets it see your serial numbers or your password." : "Hackbook never lets it erase a drive or see your serial numbers."}</div>`,
    buttons: [{ label: "Done", kind: "primary", value: null }],
    mount(el) {
      const show = (id) => Object.keys(AGENTS).forEach((other) => el.querySelector(`#how-${other}`)?.classList.toggle("away", other !== id));
      show("claude");
      onPick(el, "agent", show);
      // A release without the logos shows the names.
      el.querySelectorAll(".agents img").forEach((img) => img.addEventListener("error", () => {
        img.nextElementSibling.hidden = false;
        img.remove();
      }));
      el.querySelectorAll("[data-copy]").forEach((b) => b.addEventListener("click", async () => {
        const code = b.previousElementSibling, range = document.createRange();
        // Selected as well, so that the person can copy it by hand if the system says no.
        range.selectNodeContents(code);
        getSelection().removeAllRanges();
        getSelection().addRange(range);
        const copied = await navigator.clipboard.writeText(code.textContent).then(() => true, () => document.execCommand("copy"));
        b.textContent = copied ? "Copied" : mac ? "Press Command-C" : "Press Ctrl+C";
        setTimeout(() => { b.textContent = "Copy"; }, 2500);
      }));
    },
  });
}

const choice = (id, title, text, app) => `<div class="row"><div><b id="${id}">${title}</b><small>${text}</small></div>
  <button class="switch" role="switch" data-act="${id}" aria-labelledby="${id}" aria-checked="${app[id]}" ${app.locked() ? "disabled" : ""}><i></i></button></div>`;
const PARTS = [["general", "General"], ["files", "Startup Files"]];
/** The part of the settings that is open. A question in between must not lead back to the first one. */
let part = "general";

const DEEDS = {
  external: allowExternal,
  agent: connectAgent,
  async downloads(app) {
    if (!await app.sheet({
      title: "Delete the downloads?",
      body: "Your startup files and your USB stick stay as they are. Hackbook downloads macOS and the drivers again when it needs them.",
      buttons: [{ label: "Cancel", value: false }, { label: "Delete Downloads", kind: "primary", value: true }],
      cancel: false,
    })) return;
    await core.deleteDownloads();
    app.forgetMacos();
  },
  files: () => core.showBuilds(),
  async serial(app) {
    const { state } = app;
    if (!await app.sheet({
      title: "Make a new serial number?",
      body: "Do this only if Apple's page for serial numbers already knows the one in your startup files. If macOS runs on this PC, sign out of iMessage and FaceTime there first.\n\nThe startup files that you have keep the old number.",
      buttons: [{ label: "Cancel", kind: "primary", value: false }, { label: "Make New Number", value: true }],
      cancel: false,
    })) return;
    const had = await core.newSerialNumber(state.pc.id);
    const again = await app.sheet({
      title: had ? "The next files get a new number" : "There was no number yet",
      body: had ? "Make the startup files again, and then put them on your USB stick." : "This PC gets its first serial number when you make the startup files.",
      buttons: had && state.built ? [{ label: "Later", value: false }, { label: "Make New Files", kind: "primary", value: true }] : [{ label: "OK", kind: "primary", value: false }],
      cancel: false,
    });
    return again && { then: () => app.makeAgain() };
  },
};

export const openSettings = single(async (app) => {
  part = "general";
  // A deed asks its own question. Then the settings come back, unless it leads somewhere else.
  for (let again = true; again;) {
    const act = await settings(app);
    if (!DEEDS[act]) return;
    const end = await DEEDS[act](app);
    if (end) return end.then();
  }
});

async function settings(app) {
  const before = app.state.sample, { pc } = app.state;
  const kept = before || pc?.demo ? null : await core.keptHere(pc?.id ?? null).catch(() => null);
  let picked = before;
  const answer = await app.sheet({
    role: "dialog",
    wide: true,
    title: "Settings",
    html: `${before ? "" : `<div class="seg tabs" role="tablist" aria-label="Settings">${PARTS.map(([id, label]) => `<button role="tab" id="tab-${id}" data-tab="${id}" aria-controls="part-${id}">${label}</button>`).join("")}</div>`}
      <div class="parts"><div class="part" id="part-general" ${before ? "" : 'role="tabpanel" aria-labelledby="tab-general"'}>
      <h3 id="look">Appearance</h3>
      <div class="seg" role="group" aria-labelledby="look">${LOOKS.map(([id, label]) => `<button data-look="${id}" aria-pressed="${id === app.appearance}">${label}</button>`).join("")}</div>
      ${before ? `<h3 id="sample">Sample PC for this demo</h3>
      <div class="group" role="radiogroup" aria-labelledby="sample">${SAMPLES.map(([id, title, detail]) =>
        `<label class="row">${radio("sample", id, id === before)}<span class="radio"></span><div><b>${title}</b><small>${detail}</small></div></label>`).join("")}</div></div></div>`
      : `<h3>Installer drive</h3>
      <div class="group settings">${choice("external", "Show external hard drives and SSDs", "They often hold backups. Making the installer erases the whole drive.", app)}</div>
      <h3>AI agents</h3>
      <div class="group settings">${setting("Get help from an AI agent", app.state.mac ? "It can find out what does not work here and repair it. It is told to ask you before every change." : "It can read the start logs and repair your startup files. It is told to ask you before every change.", "agent", "Set Up...")}</div>
      <h3>New versions</h3>
      <div class="group settings">${choice("news", "Tell me about new versions", "Hackbook asks GitHub once a day. It sends nothing about you or this PC.", app)}</div></div>
      <div class="part" id="part-files" role="tabpanel" aria-labelledby="tab-files">
      <h3>For the next files you make</h3>
      <div class="group settings">${choice("pictures", "Start menu with pictures", "Off shows a plain list of words, for screens that have trouble with pictures.", app)}
        ${choice("logs", "Write start logs", "OpenCore writes a file about every start to the installer drive. It shows why macOS does not start.", app)}</div>
      ${onThisPc(app, kept)}</div></div>`}
      ${kept ? `<p class="version-of">Hackbook ${esc(kept.version)}</p>` : ""}`,
    buttons: [{ label: "Done", kind: "primary", value: "done" }],
    mount(el, close) {
      const tabs = [...el.querySelectorAll("[data-tab]")];
      const open = (id) => {
        part = id;
        tabs.forEach((tab) => {
          const on = tab.dataset.tab === id;
          tab.setAttribute("aria-selected", String(on));
          tab.tabIndex = on ? 0 : -1;
          el.querySelector(`#part-${tab.dataset.tab}`).classList.toggle("away", !on);
        });
      };
      if (tabs.length) open(part);
      tabs.forEach((tab, i) => {
        tab.addEventListener("click", () => open(tab.dataset.tab));
        tab.addEventListener("keydown", (e) => {
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          const next = tabs[(i + (e.key === "ArrowRight" ? 1 : tabs.length - 1)) % tabs.length];
          open(next.dataset.tab);
          next.focus();
        });
      });
      const looks = el.querySelectorAll("[data-look]"), samples = el.querySelectorAll('[name="sample"]');
      looks.forEach((b) => b.addEventListener("click", () => {
        app.setAppearance(b.dataset.look);
        looks.forEach((other) => other.setAttribute("aria-pressed", other === b));
      }));
      samples.forEach((input) => {
        input.disabled = app.locked();      // not while a check or a job runs
        input.addEventListener("change", () => { picked = input.value; });
      });
      el.querySelectorAll("[data-act]").forEach((b) => b.addEventListener("click", () => {
        if (["pictures", "logs", "news"].includes(b.dataset.act)) {
          app.choose(b.dataset.act, !app[b.dataset.act]);
          return b.setAttribute("aria-checked", String(app[b.dataset.act]));
        }
        if (b.dataset.act !== "external" || !app.external) return close(b.dataset.act);
        app.setExternal(false);           // hiding them needs no question
        b.setAttribute("aria-checked", "false");
      }));
    },
  });
  if (answer === "done" && picked !== before) await app.useSample(picked);
  return answer;
}

const SHAPES = [["laptop", "Laptop"], ["desktop", "Desktop PC", "A case with a separate screen"], ["miniPc", "Mini PC", "A small box, such as an Intel NUC"], ["allInOne", "All-in-one", "The PC is built into the screen"]];

/** Asks what kind of PC it is. Null when the person cancels. */
export async function askShape(app, opened = false) {
  let picked = null;
  const answer = await app.sheet({
    role: "dialog",
    title: opened ? "What kind of PC is in the report?" : "What kind of PC is this?",
    body: opened ? "The report comes from another PC and does not say it. The result depends on it." : "Hackbook could not tell, and the result depends on it.",
    html: `<div class="group pick" role="radiogroup" aria-labelledby="sheet-title">${SHAPES.map(([id, title, detail]) =>
      `<label class="row">${radio("shape", id, false)}<span class="radio"></span><div><b>${title}</b>${detail ? `<small>${detail}</small>` : ""}</div></label>`).join("")}</div>`,
    buttons: [{ label: "Cancel", value: null }, { label: "Continue", kind: "primary", value: "tell", disabled: true }],
    mount: (el, close, api) => el.querySelectorAll('[name="shape"]').forEach((input) => input.addEventListener("change", () => {
      picked = input.value;
      api.enable("tell", true);
    })),
  });
  return answer && picked;
}

/** Asks which graphics macOS uses. The PC with the answer, or null when nothing changes. */
export async function tellDisplay(app, pc) {
  const now = pc.displays.find((d) => d.now)?.id;
  let picked = now;
  const answer = await app.sheet({
    role: "dialog",
    title: "Which graphics should macOS use?",
    body: "macOS shows the picture through one of them, so connect your monitor there. A version that can't use your choice takes the other one.",
    html: `<div class="group pick" role="radiogroup" aria-labelledby="sheet-title">${pc.displays.map((d) =>
      `<label class="row">${radio("display", d.id, d.id === now)}<span class="radio"></span><div><b>${esc(d.name)}</b><small>${esc(d.text)}</small></div></label>`).join("")}</div>`,
    buttons: [{ label: "Cancel", value: null }, { label: "Use It", kind: "primary", value: "tell", disabled: true }],
    mount: (el, close, api) => el.querySelectorAll('[name="display"]').forEach((input) => input.addEventListener("change", () => {
      picked = input.value;
      api.enable("tell", picked !== now);
    })),
  });
  return answer && core.tellDisplay(pc.id, picked);
}

/** Asks for the number of cores, and again if it can't be right. The PC with it, the same PC for "I don't know", or null when the person cancels. */
export async function tellCores(app, pc, opened = false) {
  for (let wrong = null; ;) {
    const count = await askCores(app, pc, wrong, opened);
    if (!count || count === "unknown") return count && pc;
    wrong = null;
    try {
      const doubt = await core.coresInDoubt(pc.id, count);
      const told = await core.tellCores(pc.id, count, !!doubt);      // an impossible number ends here
      if (!doubt || await app.sheet({
        title: doubt.title,
        body: doubt.body,
        buttons: [{ label: `Yes, Use ${count}`, value: true }, { label: "Enter Another Number", kind: "primary", value: false }],
        cancel: false,
      })) return told;
    } catch (error) {
      if (typeof error !== "string") throw error;
      wrong = error;
    }
  }
}

/** The number, "unknown", or null. `wrong` says why the last answer can't be right. */
async function askCores(app, { report, cores }, wrong, opened) {
  const cpu = report.parts.find((p) => p.kind === "cpu").model;
  let count = 0;
  const answer = await app.sheet({
    role: "dialog",
    title: `How many cores does the processor ${opened ? "of that PC " : ""}have?`,
    body: wrong ? `${wrong} ${cores ? "" : "If you are not sure, choose I Don't Know."}`
      : cores ? `You told Hackbook that it has ${cores.count}. If you change the number, you choose macOS and make the files again.`
      : "Cores are the parts of a processor that do the work, and Hackbook could not count yours. Threads are another number, often twice as high.",
    html: `${note("search", "Where to find it", `${opened ? "In Windows on that PC, not on this one," : "In Windows,"} open Task Manager and choose Performance, then CPU. The number is beside Cores. Or search the web for ${cpu} and look for its number of cores.`)}
      <div class="count"><label for="core-count">Number of cores</label><input type="text" id="core-count" inputmode="numeric" maxlength="3" autocomplete="off"></div>`,
    buttons: [{ label: "Cancel", value: null }, ...(cores ? [] : [{ label: "I Don't Know", value: "unknown" }]), { label: "Continue", kind: "primary", value: "tell", disabled: true }],
    mount(el, close, api) {
      const field = el.querySelector("#core-count");
      field.addEventListener("input", () => {
        count = /^\d+$/.test(field.value.trim()) ? Number(field.value) : 0;
        api.enable("tell", count > 0);
      });
    },
  });
  return answer === "tell" ? count : answer;
}

/** Old startup files would change what the build reads, so it is asked once before the first one. */
export async function askStart(app) {
  const { state } = app;
  state.direct ||= await app.sheet({
    title: "Did this PC start in its usual way?",
    body: "If you have ever used OpenCore or Clover on this PC, start your system directly from the PC's own boot menu first, and then open Hackbook again. If you don't know these names, your PC started in its usual way.",
    buttons: [{ label: "Cancel", value: false }, { label: "Yes, It Did", kind: "primary", value: true }],
    cancel: false,
  });
  return state.direct;
}

/** The two ways to install macOS. True for the one without internet, and null when the person cancels. */
export async function askWay(app, { online, whole }, now) {
  let picked = now;
  const row = (way, value) => `<label class="row">${radio("way", value, value === picked)}<span class="radio"></span><div><b>${esc(way.title)}</b><small>${esc(way.body)}</small></div></label>`;
  return app.sheet({
    wide: true,
    role: "dialog",
    title: "How do you want to install macOS?",
    body: "Both come straight from Apple, and Hackbook checks every part.",
    html: `<div class="group pick ways" role="radiogroup" aria-labelledby="sheet-title">${row(online, false)}${row(whole, true)}</div>`,
    buttons: [{ label: "Cancel", value: null }, { label: "Continue", kind: "primary", value: "go" }],
    mount: (el) => el.querySelectorAll('[name="way"]').forEach((input) => input.addEventListener("change", () => { picked = input.value === "true"; })),
  }).then((answer) => answer && picked);
}

/** Apple's licence, and the size of the download. Exactly two buttons, and none of them is the Return key's. */
export const askLicence = (app, { body, licence, agree, whole }) => app.sheet({
  title: licence.title,
  body: `${licence.body}\n\n${app.state.whole ? whole.about : body}`,
  buttons: [{ label: "Cancel", value: false }, { label: agree, value: true }],
  cancel: false,
});

/** The drive that the files were made for is not in this PC any more. */
export async function needDrive(app) {
  if (await app.sheet({
    title: "Choose a drive first",
    body: "The drive that these files were made for is not in this PC now. Choose another one and make the files for it. After that, you can go on here.",
    buttons: [{ label: "Cancel", value: false }, { label: "Choose macOS", kind: "primary", value: true }],
    cancel: false,
  })) app.go("choose");
}

/** One text as it is, several as a list that opens. */
const texts = (title, notes) => (notes.length === 1 ? { title: notes[0].title, body: notes[0].body } : { wide: true, title, html: folds(notes, "sheet-notes") });

/** Texts to read. `more` is one thing that can be done about them: {label, act}. */
export async function readNotes(app, title, notes, more) {
  const done = { label: "Done", kind: "primary", value: false };
  if (await app.sheet({ ...texts(title, notes), role: "dialog", buttons: more ? [{ label: more.label, value: true }, done] : [done], cancel: false })) await more.act();
}

/** Notes about the PC as a whole. False when the person wants to stay on the page. */
export const showNotes = (app, notes) => app.sheet({
  ...texts("Good to know about this PC", notes),
  buttons: [{ label: "Back", value: false }, { label: "Continue", kind: "primary", value: true }],
  cancel: false,
});

const ANSWERS = [
  ["What does Hackbook do?", "It checks the parts in your PC, prepares the startup files for macOS and makes a USB stick to install from. A guide then shows you each step. Every PC is different, so nobody can promise that macOS starts on yours."],
  ["Can I lose my files?", "Checking changes nothing. Making the stick erases everything on it, and Hackbook asks you first. It never touches the drives inside this PC. Installing macOS erases the drive you choose for it. Back up your files before you start."],
  ["Can I install without internet?", "Yes, from macOS Big Sur on. After the startup files are finished, choose Without internet. All of macOS then goes on the USB stick, which has to have 16 or 32 GB."],
  ["Do I always need the USB stick?", "At first, yes. When macOS runs well, open the stick in macOS and double-click the file Start without the stick. It copies the startup files to the drive with macOS. If the file is not on your stick, build again and update the stick."],
  ["Can I go back to Windows?", "Yes, if macOS goes on a separate drive. Windows stays on its own drive, and the guide shows how to undo the settings you changed. If you erase the drive with Windows on it, you have to install Windows again."],
  ["Can an AI agent help me?", "Yes. Claude, ChatGPT, OpenCode and other agents can read the start logs, find out why macOS does not start and repair the startup files. Choose Settings, then Set Up next to AI agents."],
  ["Is this allowed?", "Apple's licence allows macOS only on Apple computers, so going ahead is your own decision. Hackbook is not connected to Apple."],
];

export async function openHelp(app) {
  const tell = await app.sheet({
    role: "dialog",
    wide: true,
    title: "Get Help",
    html: ANSWERS.map(([question, answer]) => `<details><summary>${question}</summary><p>${answer}</p></details>`).join(""),
    buttons: [{ label: "Tell Others How It Went...", value: true }, { label: "Done", kind: "primary", value: false }],
    cancel: false,
  });
  if (tell) await openTell(app);
}

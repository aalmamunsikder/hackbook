// The check of the USB ports, between the choice of macOS and the build. Most PCs name their sockets, and then nobody
// sees this page before the build, or only if some sockets have to be slower. Otherwise the person tries one socket after the other, and Hackbook watches. Nobody
// has to do it: without it Hackbook takes the ports that are most likely sockets. From every state of the page the person
// can also choose the ports in a table: table.js.
import * as core from "../core.js";
import { dot, esc, heading, icon, note, single, usbStick, words } from "../parts.js";
import { needDrive } from "../sheets.js";
import { startBuild } from "./choices.js";
import { askSheet, mountTable, settled, show, startTable, tableView } from "./table.js";

const SIGN = {
  found: () => dot("good", true), now: () => dot("good", true), care: () => dot("care", true),
  waiting: () => `<span class="ring"></span>`, built_in: () => `<span class="accent">${icon("cpu", 20, 1.7)}</span>`,
};
const SAID = { found: "Found", now: "Found", care: "Found, with a note", waiting: "Not found yet", built_in: "Built in" };
const row = ({ title, detail, state }) => `<div class="row ${state}" role="listitem"><span class="sign" role="img" aria-label="${SAID[state]}">${SIGN[state]()}</span>${words(title, detail)}</div>`;
const caption = ({ found, expected, live }) => `<div class="pills" aria-hidden="true">${Array.from({ length: expected }, (_, i) => `<i class="${i < found ? "on" : ""}"></i>`).join("")}</div><b>${esc(live.title)}</b>${esc(live.detail)}`;

/** The table has changes that are not saved, and new files would not have them. True if the person builds without them. That
 * counts until the table is on the screen again. */
export async function askTable(app) {
  if (!app.unsavedPorts || app.state.opened) return true;
  const answer = await app.sheet({
    title: "Build without your USB choice?",
    body: "You have changed the table on the page USB Ports, but not finished it there. The new files would not have it. To use it, open the page and choose Continue.\n\nIf you build without it, Hackbook does not ask again. Your changes stay on that page until you close Hackbook.",
    buttons: [{ label: "Cancel", value: null }, { label: "Build Without It", value: "build" }, { label: "Open USB Ports", kind: "primary", value: "open" }],
  });
  if (answer === "open") await checkPorts(app);
  if (answer === "build") app.keepUnsaved(false);
  return answer === "build";
}

/** The question about finished files with other USB ports than the person wants: `old_ports` of `lastFiles`. */
const OLD = {
  chosen: {
    title: "Use files without your last USB choice?",
    body: "The USB ports were chosen or have changed after these files were made. Make new files, so that they fit. If you have made a USB stick already, it has the old ones too.",
    way: { label: "Make New Files", kind: "primary", value: "new" },
  },
  // New files would not have the choice either.
  doesNotFit: {
    title: "Your own USB choice does not fit any more",
    body: "The USB ports of this PC have changed after these files were made, for example by a new card or a BIOS setting. They still have your old choice, so a socket may not work in macOS. Open USB Ports to choose again, or to go on with the automatic map. If you have made a USB stick already, it has the old files too.",
    way: { label: "Open USB Ports", kind: "primary", value: "open" },
  },
};
/** Finished files can have other USB ports than the person wants. True if they are good, or the person wants them anyway. An
 * agent can have made new ones meanwhile, so Rust is asked each time. */
export async function askOld(app) {
  const { state } = app;
  if (state.pc.demo || !state.built) return true;
  await app.hold(app.newAdvice());
  if (!app.isOld()) return true;
  const made = state.builds[app.choice()], { title, body, way } = OLD[made.old];
  const answer = await app.sheet({ title, body, buttons: [{ label: "Cancel", value: null }, { label: "Use These Files", value: "use" }, way] });
  if (answer === "new") await startBuild(app);
  if (answer === "open") await checkPorts(app);
  if (answer !== "use") return false;
  made.wanted = true;
  app.sync();
  if (app.onPage("files")) app.redraw();
  return true;
}

/** Goes to the page, or straight to the build if nobody has to try anything on this PC. */
export async function toPorts(app) {
  if (await open(app) && !app.state.ports.skip) app.go("ports");
  else await startBuild(app);
}
/** From the finished files, because a socket does not work. */
export const checkPorts = single(async (app) => {
  if (!app.state.drive) return needDrive(app);
  if (await open(app)) return app.go("ports");
  await app.sheet({
    title: "The sockets of this PC can't be checked",
    body: "Its firmware does not say which port is which, so your files have the general set-up for USB. If a socket does not work in macOS, try the others. The ones at the back of a desktop PC are often the best.",
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
});
async function open(app) {
  const { state } = app, { pc } = state, page = await app.hold(core.ports(pc.id, false));
  if (state.pc !== pc) return false;
  state.ports = page;
  if (!page?.table) app.keepUnsaved(false);
  read = true;
  return !!page;
}
/** The page has just been asked for. When it comes back from the history, it is asked for again. */
let read = false;

/** Finished files that already have this result are shown again, as from the page before. */
const onward = async (app, skipped = false) => {
  const { state } = app, made = state.builds[app.choice()];
  // Nobody knows if files from before the start of the program have it.
  if (state.built && !made.old && (made.here || skipped)) return await app.filesThere() ? app.go("files") : app.filesGone();
  return startBuild(app);
};
const goOn = single(async (app) => {
  const { state } = app;
  await settled();                      // a name can still be on the way
  const { saved, ask, table } = state.ports;
  if (!saved) {
    if (table ? table.ask && !await askSheet(app, table.ask) : ask && !await app.sheet({
      ...ask,
      buttons: [{ label: "Go On", value: true }, { label: "Keep Trying", kind: "primary", value: false }],
      cancel: false,
    })) return;
    if (await core.keepPorts(state.pc.id)) app.newPorts();
    app.keepUnsaved(false);
    await open(app);
    app.redraw();                       // stays behind the next question, and after Cancel
  }
  await onward(app);
});
const again = async (app) => {
  app.state.ports = await core.ports(app.state.pc.id, true);
  if (app.state.ports) app.redraw();
  else await onward(app);
};
const choose = single(async (app) => {
  const page = await core.choosePorts(app.state.pc.id, { do: "open" });
  if (!page) return;
  startTable();
  app.state.ports = page;
  app.redraw();
  document.getElementById("page").focus({ preventScroll: true });
  app.say(`${page.title}. ${page.body}`);
});
/** The way back from a choice by hand. The page then shows what Hackbook has found. After Cancel, nothing has changed. */
const useAutomatic = single(async (app) => {
  await settled();
  const { table, automatic } = app.state.ports, ask = table ? table.automatic.ask : automatic;
  if (ask && !await askSheet(app, ask)) return;
  if (await core.skipPorts(app.state.pc.id, true)) app.newPorts();
  app.keepUnsaved(false);
  if (!await open(app)) return onward(app);
  app.redraw();
  app.say(`${app.state.ports.title}. ${app.state.ports.body}`);
});
const skip = single(async (app) => {
  if (await core.skipPorts(app.state.pc.id)) app.newPorts();
  await onward(app, true);
});

const hint = (page) => (page.note ? note("caution", page.note.title, page.note.detail) : "") + (page.tip ? note("usb", page.tip.title, page.tip.detail)
  : page.by_itself ? note("usb", "Does a socket not work in macOS?", "Then try them one after the other, or choose them yourself.")
  : page.saved ? "" : note("eye", "Any stick, mouse or keyboard will do", "Plug it straight into the PC, not into a hub. Hackbook only watches the ports and doesn't open your files."));

export const ports = {
  id: "ports",
  step: 2,
  title: "USB Ports",
  subtitle: ({ state: { pc, release } }) => `macOS ${pc.choices.find((c) => c.id === release)?.name ?? ""} for ${pc.report.pc}`,
  status: ({ state }) => state.ports?.status ?? "",
  buttons(app) {
    const { ports: page } = app.state, automatic = { label: "Use Automatic", act: () => useAutomatic(app) };
    const others = page?.fixed ? [] : page?.table ? [automatic] : [
      page?.by_hand ? automatic : page?.saved ? { label: page.by_itself ? "Try Them" : "Check Again", act: () => again(app) } : { label: "Skip", act: () => skip(app) },
      { label: "Choose Yourself...", act: () => choose(app) },
    ];
    return [
      // Somebody whose socket does not work comes from the finished files, and not from the step before.
      { label: "Back", act: () => (app.cameFrom("files") ? app.backward() : app.back()) },
      ...others,
      { label: "Continue", kind: "primary", disabled: !page?.enough, act: () => goOn(app) },
    ];
  },
  view({ state: { ports: page } }) {
    if (!page) return heading("Try your USB sockets", "One moment.");
    if (page.table) return tableView(page);
    return `<div class="split ports">
      <div class="stage">${usbStick("silver")}<div class="caption">${caption(page)}</div></div>
      <div class="side">
        ${heading(page.title, page.body)}
        <div class="group sockets" role="list">${page.rows.map(row).join("")}</div>
        <div class="hints">${hint(page)}</div>
      </div></div>`;
  },
  mount(el, app) {
    const { state } = app, $ = (css) => el.querySelector(css);
    const leave = state.ports?.table ? mountTable(el, app) : null;
    let here = true, seen = state.ports?.number;
    function update(page) {
      const old = state.ports;
      if (!here || page.number < old.number) return;
      if (old.table) return show(page);
      if (page.table) {
        state.ports = page;
        return app.redraw();
      }
      if (JSON.stringify({ ...page, number: 0 }) === JSON.stringify({ ...old, number: 0 })) return;
      state.ports = page;
      $(".caption").innerHTML = caption(page);
      $(".sockets").innerHTML = page.rows.map(row).join("");
      if (hint(page) !== hint(old)) $(".hints").innerHTML = hint(page);
      app.refresh();
      if (page.live.title !== old.live.title) app.say(`${page.live.title}. ${page.live.detail}`);
    }
    async function watch() {
      const again = !read;
      read = false;
      if (again) {
        const page = await core.ports(state.pc.id, false);
        if (!here || !page) return;
        const other = page.saved !== state.ports.saved || page.title !== state.ports.title;
        update(page);
        if (other) return app.redraw();
      }
      while (here && state.ports && !state.ports.saved) {
        const page = await core.waitForPorts(seen);
        if (!page) return;                  // the result is kept
        seen = page.number;
        update(page);
      }
    }
    watch().catch((error) => here && app.fail(error));
    return () => {
      here = false;
      leave?.();
    };
  },
};

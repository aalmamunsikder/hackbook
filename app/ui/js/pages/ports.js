// The check of the USB ports, between the choice of macOS and the build. Most PCs name their sockets, and then nobody
// sees this page before the build, or only if some sockets have to be slower. Otherwise the person tries one socket after the other, and Hackbook watches. Nobody
// has to do it: without it Hackbook takes the ports that are most likely sockets.
import * as core from "../core.js";
import { dot, esc, heading, icon, note, single, usbStick, words } from "../parts.js";
import { needDrive } from "../sheets.js";
import { startBuild } from "./choices.js";

const SIGN = {
  found: () => dot("good", true), now: () => dot("good", true), care: () => dot("care", true),
  waiting: () => `<span class="ring"></span>`, built_in: () => `<span class="accent">${icon("cpu", 20, 1.7)}</span>`,
};
const SAID = { found: "Found", now: "Found", care: "Found, with a note", waiting: "Not found yet", built_in: "Built in" };
const row = ({ title, detail, state }) => `<div class="row ${state}" role="listitem"><span class="sign" role="img" aria-label="${SAID[state]}">${SIGN[state]()}</span>${words(title, detail)}</div>`;
const caption = ({ found, expected, live }) => `<div class="pills" aria-hidden="true">${Array.from({ length: expected }, (_, i) => `<i class="${i < found ? "on" : ""}"></i>`).join("")}</div><b>${esc(live.title)}</b>${esc(live.detail)}`;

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
  const { state } = app, { saved, ask } = state.ports;
  if (!saved) {
    if (ask && !await app.sheet({
      ...ask,
      buttons: [{ label: "Go On", value: true }, { label: "Keep Trying", kind: "primary", value: false }],
      cancel: false,
    })) return;
    await core.keepPorts(state.pc.id);
    app.newPorts();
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
const skip = single(async (app) => {
  if (await core.skipPorts(app.state.pc.id)) app.newPorts();
  await onward(app, true);
});

const hint = (page) => page.tip ? note("usb", page.tip.title, page.tip.detail)
  : page.by_itself ? note("usb", "Does a socket not work in macOS?", "Then try them yourself, one after the other.")
  : page.saved ? "" : note("eye", "Any stick, mouse or keyboard will do", "Plug it straight into the PC, not into a hub. Hackbook only watches the ports and doesn't open your files.");

export const ports = {
  id: "ports",
  step: 2,
  title: "USB Ports",
  subtitle: ({ state: { pc, release } }) => `macOS ${pc.choices.find((c) => c.id === release)?.name ?? ""} for ${pc.report.pc}`,
  status: ({ state }) => state.ports?.status ?? "",
  buttons(app) {
    const { ports: page } = app.state;
    return [
      { label: "Back", act: () => app.back() },
      page?.saved ? { label: page.by_itself ? "Try Them Yourself" : "Check Again", act: () => again(app) } : { label: "Skip", act: () => skip(app) },
      { label: "Continue", kind: "primary", disabled: !page?.enough, act: () => goOn(app) },
    ];
  },
  view({ state: { ports: page } }) {
    if (!page) return heading("Try your USB sockets", "One moment.");
    return `<div class="split ports">
      <div class="stage">${usbStick("silver")}<div class="caption">${caption(page)}</div></div>
      <div class="side">
        ${heading(page.title, page.body)}
        <div class="group sockets" role="list">${page.rows.map(row).join("")}</div>
        ${hint(page)}
      </div></div>`;
  },
  mount(el, app) {
    const { state } = app, $ = (css) => el.querySelector(css);
    let here = true;
    function update(page) {
      const old = state.ports;
      if (!here || JSON.stringify(page) === JSON.stringify(old)) return;
      state.ports = page;
      $(".caption").innerHTML = caption(page);
      $(".sockets").innerHTML = page.rows.map(row).join("");
      if (hint(page) !== hint(old)) $(".sockets").nextElementSibling.outerHTML = hint(page);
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
        const page = await core.waitForPorts();
        if (!page) return;                  // the result is kept
        update(page);
      }
    }
    watch().catch((error) => here && app.fail(error));
    return () => { here = false; };
  },
};

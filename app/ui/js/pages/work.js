// The three pages that wait for a job: building the startup files, getting macOS and making the USB stick.
// What the person reads after a real build is in files.js, and what comes before the stick in stick.js.
import * as core from "../core.js";
import { askLicence, askStart, readNotes } from "../sheets.js";
import { AREAS, badge, button, dot, esc, heading, kindOf, mark, note, spinFans, stickTone, tower, usbStick } from "../parts.js";
import { toStick } from "./stick.js";

const real = ({ state }) => !state.pc.demo;
const nameOf = ({ pc, release }) => pc.choices.find((c) => c.id === release)?.name ?? "";
const subtitle = ({ state }) => `macOS ${nameOf(state)} for ${state.pc.report.pc}`;
const caption = (title, detail = "") => `<b>${esc(title)}</b>${esc(detail)}`;
/** The first text, and a button for the rest. */
const some = (notes) => {
  const [first, ...rest] = notes;
  return note(first.caution ? "caution" : first.glyph ?? "about", first.title, first.body).replace(/<\/div>$/, `${rest.length ? button(`${rest.length} More...`, "", "data-more") : ""}</div>`);
};
const timeLeft = (s) => `About ${s} ${s === 1 ? "second" : "seconds"} left`;

const SIGN = { past: dot("good", true), now: `<span class="spin"></span>`, "": `<span class="ring"></span>` };
const WORD = { past: "Done", now: "Working", "": "" };
const row = (title, when) => `${SIGN[when]}<span>${esc(title)}</span><span>${WORD[when]}</span>`;

/** `done` names the state field that is true once the job has finished. `extra` gives the texts below the list: [{title,
 * body, glyph, caution}]. `asksToStop`: the job decides when it ends after Stop, and then it says what is left. */
function working({ id, step, title, status, done, before, after, next, picture, rest, extra, start, show = () => {}, mayStop, asksToStop = () => false, leave = (app) => app.back(), explain = (app, error) => app.fail(error) }) {
  const val = (v, app) => (typeof v === "function" ? v(app) : v);
  let tasks = [];        // kept, so coming back shows the finished list
  let halt = () => {};
  const finished = (app) => app.state[done];
  return {
    id, step, title, subtitle, cls: "working",
    status: ({ state }) => called(id === "write" ? state : {}, state[done] ? status[1] : !state.canStop ? "This step can't be stopped. It takes a moment." : state.stopping ? "It stops as soon as that is safe." : status[0]),
    buttons: (app) => [
      finished(app) ? { label: "Back", act: () => app.back() }
        : { label: app.state.stopping ? "Stopping..." : "Stop", disabled: app.state.stopping || !app.state.canStop, act: () => halt() },
      { label: "Continue", kind: "primary", disabled: !finished(app), act: () => next(app) },
    ],
    view: (app) => `<div class="split">
      <div class="stage">${picture(app)}<div class="caption">${caption(...rest(app))}</div></div>
      <div class="side">
        ${heading(...val(finished(app) ? after : before, app))}
        <div class="meter" role="progressbar" aria-label="${esc(title)}" aria-valuemin="0" aria-valuemax="100"><i></i></div>
        <div class="under"><span></span><span></span></div>
        <div class="group tasks" role="list"></div>
        <div class="extra">${some(extra(app))}</div>
      </div></div>`,

    mount(el, app) {
      const $ = (s) => el.querySelector(s);
      const stage = $(".stage"), meter = $(".meter"), list = $(".tasks"), [percent, left] = $(".under").children;
      const { state } = app;
      // A real job can be done with a part in no time, so the outline stays at each one for a moment. The words below the
      // picture wait with it. `pointed` is the part that is outlined now.
      let queue = [], pointed = null, pointing = 0;
      const put = ({ title, detail, about = null }) => {
        $(".caption").innerHTML = caption(title, detail);
        if (about !== pointed) show(stage, pointed = about, true);
      };
      const point = () => {
        pointing = 0;
        if (!running || !queue.length) return;
        put(queue.shift());
        pointing = setTimeout(point, 420);
      };
      const tell = (now) => {
        const last = queue.at(-1), about = now.about ?? null;
        if (last && (last.about ?? null) === about) queue[queue.length - 1] = now;
        else if (!last && about === pointed) return put(now);
        else queue = [...queue.slice(-3), now];
        if (!pointing) point();
      };
      let running = !finished(app), task = state.task = -1, stepNow = -1, closeSheet = null;
      $(".extra").addEventListener("click", (e) => {
        if (e.target.closest("[data-more]")) readNotes(app, "Good to know", extra(app)).catch(app.fail);
      });

      function meterTo(part, time) {
        const n = Math.floor(part * 100);
        meter.style.setProperty("--part", part);
        if (meter.getAttribute("aria-valuenow") !== `${n}`) {
          meter.setAttribute("aria-valuenow", n);
          percent.textContent = `${n}% complete`;
        }
        if (left.textContent !== time) left.textContent = time;
      }
      function tasksTo(now) {
        tasks.forEach((t, i) => {
          const when = i < now ? "past" : i === now ? "now" : "";
          const r = list.children[i] ?? list.appendChild(Object.assign(document.createElement("div"), { role: "listitem" }));
          if (r.dataset.when === when) return;
          r.dataset.when = when;
          r.className = `row ${when}`;
          r.innerHTML = row(t.title, when);
        });
      }
      function rested() {
        meterTo(1, "Finished");
        tasksTo(tasks.length);
        $(".caption").innerHTML = caption(...rest(app));
        $(".extra").innerHTML = some(extra(app));
      }
      function finish(result) {
        running = false;
        closeSheet?.("keep");
        app.job(id, true, result);
        app.setBusy(false);
        show(stage, null);
        const words = val(after, app);
        $(".head h2").textContent = words[0];
        $(".head p").textContent = words[1];
        rested();
        app.refresh();
        app.say(words.join(". "));
      }
      function on({ kind, data }) {
        if (!running) return;
        if (kind === "tasks") {
          tasks = data;
          list.innerHTML = "";
          return tasksTo(0);
        }
        if (kind === "failed") return failed(data);
        if (kind === "finished") return finish(data);
        if (data.done) return finish();
        // A real job tells what it does now. The demo has a script with times.
        if (kind === "now") {
          meterTo(data.part, [data.amount, data.left].filter(Boolean).join(", "));
          if (data.can_stop !== undefined && data.can_stop !== state.canStop) {
            state.canStop = data.can_stop;
            app.refresh();
          }
          if (data.task !== task) {
            tasksTo(data.task);
            app.say(`${tasks[data.task].title}. ${data.detail}`);      // for the download this is its size
          }
          task = state.task = data.task;
          tell(data);
          return;
        }
        meterTo(data.part, timeLeft(data.seconds_left));
        if (data.task === task && data.step === stepNow) return;
        if (data.task !== task) {
          tasksTo(data.task);
          app.say(tasks[data.task].title);
        }
        [task, stepNow] = [data.task, data.step];
        const s = tasks[task].steps[stepNow];
        if (s) $(".caption").innerHTML = caption(s.title, s.detail);
        show(stage, s?.part ?? null, true);
      }
      async function failed(error) {
        running = false;
        closeSheet?.("keep");
        app.setBusy(false);
        show(stage, null);
        if (error?.stopped && state.closing) return core.appWindow.close();
        // The page can start again after its explanation, or it leads somewhere else.
        if (id === "write") app.stickFailed(error);
        const again = await explain(app, error);
        if (again === true) app.redraw();
        else if (again !== "gone") leave(app);
      }
      function end() {
        running = false;
        core.stop();
        app.setBusy(false);
      }

      if (!running) {
        rested();
        return;
      }
      halt = async () => {
        const stop = !mayStop || await mayStop(app, (close) => { closeSheet = close; });
        closeSheet = null;
        if (!stop || !running) return;
        if (asksToStop(app)) return stopStick(app);
        end();
        leave(app);
      };
      tasks = [];
      Object.assign(state, { canStop: true, stopping: false, closing: false });
      meterTo(0, "Starting");
      tasksTo(0);
      app.setBusy(true);
      show(stage, null, true);
      app.job(id, false);
      start(app, on).catch((error) => running && failed(error));
      return () => {
        halt = () => {};
        if (running) end();
      };
    },
  };
}

/** Asks the job of a real stick to stop. It may refuse, and otherwise it ends with a failure that says what the stick is good for. */
export async function stopStick(app, closing = false) {
  const { state } = app;
  if (state.stopping) return;
  Object.assign(state, { stopping: true, closing });
  app.refresh();
  if (await core.stop() || !state.busy) return;
  Object.assign(state, { stopping: false, closing: false });
  app.refresh();
  await app.sheet({
    title: "The stick can't be stopped right now",
    body: "It is being erased or finished, and stopping would do harm. This takes a moment.",
    buttons: [{ label: "OK", kind: "primary", value: null }],
  });
}

/** Failures that the person can clear up, and then the same job can go on. */
const AGAIN = ["no_password", "no_internet", "no_space"];
/** Some of the others help themselves too, such as a file that a virus scanner held. Then their own words say so. */
const mayAgain = ({ kind, body } = {}) => AGAIN.includes(kind) || (kind === "other" && /\btry again\b/i.test(body));
const yesNo = (app, title, body, yes) => app.sheet({ title, body, buttons: [{ label: "Cancel", value: false }, { label: yes, kind: "primary", value: true }], cancel: false });

// ---------------------------------------------------------------- the startup files
export const build = working({
  id: "build", step: 2, title: "Build", done: "built",
  next: (app) => app.go(real(app) ? "files" : "usb"),
  status: ["You can keep using this PC.", "You can keep using this PC."],
  before: ["Building your startup files", "These tell macOS how to work with your hardware."],
  after: (app) => ["Your startup files are ready", real(app) ? "OpenCore's own checker found no mistakes. Nobody has tested them on a PC like yours." : "Next, you make the USB stick."],
  picture: ({ state }) => tower(0.7, true, kindOf(state.pc)),
  rest: ({ state }) => [state.pc.report.pc, state.pc.report.summary],
  extra: () => [{ glyph: "lock", title: "Everything stays in one folder", body: "Windows and your own files are not touched. You can delete the folder at any time. No USB stick is needed yet." }],
  start: (app, on) => core.build(app.state.pc.id, app.state.release, app.state.drive, { untested: true, direct_start: app.state.direct }, app.state.tries, app, on),
  /** Files that were finished before are still there. If they are for the same version and drive, their page comes back. */
  leave(app) {
    app.state.making = false;
    app.sync();
    if (app.state.built) app.go("files");
    else app.back();
  },
  /** True when the build should start again. */
  async explain(app, error) {
    const { state } = app;
    if (error?.stopped) return false;
    if (mayAgain(error ?? {})) return yesNo(app, error.title, error.body, "Try Again");
    if (error?.kind === "start_not_known") {
      state.direct = false;
      return askStart(app);
    }
    if (error?.kind !== "does_not_fit" || !state.tries.length) return void await app.fail(error);
    // Remembered changes can stop fitting, for example after an update of Hackbook.
    const fresh = await yesNo(app, "A change from last time no longer fits", "Hackbook can't use it for this PC any more. You can make the files without your earlier changes. Nothing on this PC was changed.", "Start Fresh");
    if (fresh) state.tries = [];
    return fresh;
  },
  show(stage, part, on = false) {
    spinFans(stage, on);
    mark(stage, AREAS[part] ?? []);
  },
});

// ---------------------------------------------------------------- macOS from Apple
/** What the person has chosen to get: {here, size}. */
const part = ({ apple, whole }) => (whole ? apple.whole : apple);

export const macos = working({
  id: "macos", step: 3, title: "USB Stick", done: "macos",
  next: (app) => app.go("usb"),
  status: ["If you stop, the download goes on from there next time.", "Next, you choose the USB stick."],
  before: ({ state }) => (part(state).here ? ["Checking macOS", "It was downloaded from Apple before."] : [state.whole ? "Getting all of macOS from Apple" : "Getting macOS from Apple", "You can use other programs while this runs. No USB stick is needed yet."]),
  after: ({ state }) => [state.gotMacos.title, state.gotMacos.body],
  picture: ({ state }) => badge(state.release, nameOf(state)),
  rest: ({ state }) => [`macOS ${nameOf(state)}`, part(state).size ? `About ${part(state).size}, straight from Apple` : "Straight from Apple"],
  extra: ({ state }) => (state.macos && state.gotMacos.note ? [state.gotMacos.note]
    : state.whole ? [{ glyph: "clock", title: "This can take hours", body: "All of macOS comes now, so that the installation needs no internet. You can stop at any time, and the download goes on from there next time. Every part is checked." }]
    : [{ glyph: "shield", title: "Every part is checked", body: "Apple signs this download, and Hackbook uses it only if the signature is right. The installer gets the rest of macOS from Apple later, so the PC needs internet then too." }]),
  start: ({ state }, on) => core.getMacos(state.pc.id, state.release, !!state.whole, !!state.licence, on),
  leave: (app) => app.go("files"),
  async explain(app, error) {
    const { state } = app;
    if (error?.stopped) return false;
    if (error?.kind === "not_agreed") {
      state.apple = await core.aboutMacos(state.pc.id, state.release);
      return state.licence = await askLicence(app, state.apple);
    }
    // Apple's servers may answer a moment later. What is here already stays.
    return error?.kind ? yesNo(app, error.title, error.body, "Try Again") : void await app.fail(error);
  },
});

// ---------------------------------------------------------------- the USB stick
const HOW = {
  erase: ["Making the USB stick", "You can use other programs while this runs. Leave the stick plugged in."],
  update: ["Updating the USB stick", "Only the startup files are replaced. Leave the stick plugged in."],
  repair: ["Repairing the USB stick", "Only the startup files are changed. Leave the stick plugged in."],
};
/** The engine and these pages say "stick". An external drive is called a drive. `"stick":` is a name in an event. */
const called = ({ look }, text) => (look?.external ? text.replace(/USB stick\b/g, "external drive").replace(/\bstick\b(?!":)/g, "drive") : text);
const GONE = "The files that were on it are already gone. The stick will not work until you make it again.";
/** What a stop would mean. The job goes on while the person reads, so the first text is right a moment later too. */
export function stopping({ state }) {
  if (state.pc.demo) return GONE;
  if (state.order.how !== "erase") return "The startup files on the stick may not be complete then. Hackbook can repair that later.";
  return state.task > 0 ? GONE : "If Hackbook has not erased the stick yet, everything on it stays as it is.";
}

export const write = working({
  id: "write", step: 3, title: "USB Stick", done: "written",
  next: (app) => app.toGuide(),
  status: ["Keep the stick plugged in and the PC awake.", "You need this stick in the next steps."],
  before: ({ state }) => HOW[state.order.how].map((text) => called(state, text)),
  after: ({ state: { result } }) => (result ? [result.title, result.body] : ["Your USB stick is ready", "Every file was read back and checked."]),
  picture: ({ state }) => usbStick(stickTone(state.look)),
  rest: ({ state }) => [state.look.name, state.look.size],
  extra: (app, { state, state: { pc, written, result } } = app) => (written && result?.notes.length ? result.notes.map((n, i) => ({ ...n, caution: !result.released && !i }))
    : state.order.how !== "erase" ? [{ glyph: "shield", title: `${called(state, "The rest of the stick stays")}`, body: `The installer and your files on it are not changed.${app.runs() ? " Start macOS once with the new files, and then open Start without the stick on it, so that the drive has them too." : ""}` }]
    : state.gotWhole ? [{ glyph: "shield", title: "No internet needed to install", body: `All of macOS goes on ${called(state, "the stick")}. This takes longer than usual, and longer still on an older stick.` }]
    : [{ glyph: "cable", title: "You need internet to install", body: `${called(state, "The stick starts")} the installation. The full macOS is downloaded from Apple while it installs${pc.demo ? ", so keep the network cable connected." : ". The guide says how to connect this PC."}` }]),
  start: ({ state }, on) => core.write(state.look.id, state.order, state.look.external ? (event) => on(JSON.parse(called(state, JSON.stringify(event)))) : on),
  show: (stage, part, on = false) => stage.classList.toggle("busy", on),
  asksToStop: real,
  mayStop: async (app, opened) => "stop" === await app.sheet({
    title: "Stop making the stick?",
    body: called(app.state, stopping(app)),
    buttons: [{ label: "Stop", kind: "danger", value: "stop" }, { label: "Keep Going", kind: "primary", value: "keep" }],
    cancel: "keep",
    mount: (el, close) => opened(close),
  }),
  /** Every text says what the stick is good for now. Afterwards the person chooses and confirms again. */
  async explain(app, error) {
    const { state } = app;
    if (error?.kind === "by_hand") {
      state.refused = error;
      return false;
    }
    if (error?.kind === "no_files" && await yesNo(app, error.title, error.body, "Make the Files Again")) {
      await app.makeAgain();
      return "gone";
    }
    if (error?.kind === "no_macos" && await yesNo(app, error.title, error.body, "Get macOS")) {
      state.gotFor = null;
      app.go("files");
      await toStick(app);
      return "gone";
    }
    if (!["no_files", "no_macos"].includes(error?.kind)) await app.fail(error);
    return false;
  },
});

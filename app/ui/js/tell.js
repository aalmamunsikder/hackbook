// "Tell Others How It Went": the lines about this PC that the person can make public. Every line comes from
// core/src/card.rs, and nothing is sent from here: the form opens in the browser, or the text is copied.
import * as core from "./core.js";
import { esc, icon, single } from "./parts.js";

const { card } = core;
const PLACEHOLDER = { pc: "For example: ASUS PRIME B460M-A", last: "For example: Still waiting for root device" };

/** One line. What the person can change is a field, and what only they can say is a list to choose from. */
function line({ id, label, value, edit, choices }) {
  const name = (hint) => `<span>${esc(label)}<small>${hint}</small></span>`;
  // Around the list is a label too, because a press beside a control does nothing in a sheet.
  if (choices.length) return `<label class="row edit">${name(value ? "You can change this" : "You know it best")}<span class="popup"><select data-line="${esc(id)}">${value ? "" : '<option value="">Choose...</option>'}${choices.map(([key, text]) => `<option value="${esc(key)}" ${text === value ? "selected" : ""}>${esc(text)}</option>`).join("")}</select></span></label>`;
  if (edit) return `<label class="row edit">${name(value ? "You can change this" : "You can add this")}<input type="text" data-line="${esc(id)}" maxlength="${edit}" value="${esc(value)}" placeholder="${esc(PLACEHOLDER[id] ?? "")}" autocomplete="off" spellcheck="false"></label>`;
  return `<div class="row"><span>${esc(label)}</span><b>${esc(value)}</b></div>`;
}

const HONEST = `<div class="never-sent">${icon("shield", 18, 1.8)}<div><b>Never sent: serial numbers, your name, your files, startup files or the log.</b>
  <p>Hackbook sends nothing itself. GitHub is the public website where Hackbook is made. It opens in your browser with these lines, and nothing is public until you send it there. You need an account, and its name is public too.</p>
  <p>Or copy the text, and post it where you like.</p></div></div>`;

/** What to say about this page: `From` in src-tauri/src/card.rs. */
function here(app) {
  const { state } = app;
  if (state.mac) return { at: "home" };
  if (["works", "fix", "finish"].some((id) => app.onPage(id)) && state.pc) return finished(app);
  if (app.onPage("answer")) return stopped(app, state.answer.line, state.answer.tried);
  return state.why && ["why", "reason", "shown", "none"].some((id) => app.onPage(id)) ? stopped(app) : { at: "help" };
}
/** After Installing, with the answers so far. */
export const finished = ({ state }) => ({ at: "finish", pc: state.pc.id, release: state.release, drive: state.drive });
/** After a start that stopped. `last`: the line that the person has typed. `tried`: names of the changes that did not
 * help, or null if nobody has asked. */
export function stopped(app, last = "", tried = null) {
  const why = app.onPage("reason") ? app.state.reason : app.state.why;
  return { at: "stop", reached: why?.way?.known ? why.way.reached : null, last, tried };
}

/** The clipboard, and without it the old way with a selected text. */
async function copy(panel, text) {
  if (await navigator.clipboard.writeText(text).then(() => true, () => false)) return true;
  const field = Object.assign(document.createElement("textarea"), { value: text, className: "unseen" });
  const from = document.activeElement;
  panel.append(field);
  field.select();
  const done = document.execCommand("copy");
  field.remove();
  from?.focus();
  return done;
}

/** Shows the lines. `from` says which page the person comes from; without it the open page decides. */
export const openTell = single(async (app, from = here(app)) => {
  const asked = card.prepare(from);
  // From "Get Help" a job can be running behind it, and then the page waits already.
  const rows = await (app.locked() ? asked : app.hold(asked, app.state.mac ? "Looking at your hackintosh..." : app.state.pc ? "" : "Looking at this PC..."));
  const typed = {};
  const answer = await app.sheet({
    role: "dialog",
    wide: true,
    title: "Tell others how it went",
    body: "It helps the next person with a PC like yours. These lines become public:",
    html: `<div class="group public" tabindex="0" role="group" aria-label="What becomes public">${rows.map(line).join("")}</div>${HONEST}`,
    buttons: [{ label: "Cancel", value: null }, { label: "Copy Text", value: "copy" }, { label: "Open on GitHub...", kind: "primary", value: "open" }],
    cancel: null,
    mount(el) {
      const box = el.querySelector(".public"), copies = el.querySelectorAll(".buttons .btn")[1];
      // The text is ready before the press, because the clipboard only works right after one.
      let text = card.text(typed), ready = "";
      const next = () => {
        text = card.text(typed);
        const mine = text;
        mine.then((now) => { if (mine === text) ready = now; }, console.error);
      };
      next();
      const read = (e) => {
        const id = e.target.dataset.line;
        if (!id) return;
        if (id === "how-far") typed.howFar = e.target.value || null;
        else typed[id] = e.target.value;
        next();
      };
      box.addEventListener("input", read);
      box.addEventListener("change", read);
      // This button answers nothing, so the sheet stays open.
      let back = 0;
      el.addEventListener("click", async (e) => {
        if (!copies.contains(e.target)) return;
        e.stopPropagation();
        const done = await copy(el, ready || await text.catch(() => ""));
        copies.textContent = done ? "Copied" : "Not Copied";
        app.say(done ? "The text was copied." : "The text could not be copied.");
        clearTimeout(back);
        back = setTimeout(() => { copies.textContent = "Copy Text"; }, 2000);
      }, true);
    },
  });
  if (answer === "open") await card.open(typed);
});

/** The button for the bottom of a page. */
export const tellButton = (app, from) => ({ label: "Tell Others How It Went...", act: () => openTell(app, from?.(app)) });

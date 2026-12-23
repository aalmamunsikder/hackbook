// The setup window for Windows: ask, install, ready. Rust side: src-tauri/src/setup.rs.
import { button, caution, esc, icon, loadArt, tower } from "./parts.js";

const { core: { invoke }, event, window: win } = window.__TAURI__;
const $ = (id) => document.getElementById(id), root = document.documentElement, appWindow = win.getCurrentWindow();
let about = null, busy = false, shortcut = true;

const say = (title, body) => `<h2>${esc(title)}</h2><p>${esc(body)}</p>`;
const FIRST = {
  older: () => ["Update Hackbook", `This PC has version ${about.here}. Your startup files and settings stay.`, "Update"],
  same: () => ["Install Hackbook again", `Version ${about.here} is on this PC. This repairs it. Your startup files and settings stay.`, "Install Again"],
  newer: () => ["This is an older Hackbook", `This PC has version ${about.here}, and this is version ${about.version}. You don't need it.`, "Install Older Version"],
};

function show(html, buttons) {
  $("page").innerHTML = html;
  $("foot").innerHTML = buttons.map(([label, kind, , off]) => button(label, kind, off ? "disabled" : "")).join("");
  [...$("foot").children].forEach((b, i) => b.addEventListener("click", buttons[i][2]));
  $("foot").querySelector(".primary")?.focus({ preventScroll: true });
}

function first() {
  const [title, body, label] = (FIRST[about.age] ?? (() => ["Set up Hackbook", "It checks your PC, prepares the startup files and makes the USB stick for macOS.", "Install"]))();
  const old = about.age === "newer";
  show(`${say(title, body)}
    <div class="group">${[["shield", "Only for you", "No administrator password is needed."], ["drive", `Takes ${about.size}`, "Your files and drives are not touched."]].map(([glyph, b, small]) =>
      `<div class="row">${icon(glyph, 20, 1.8)}<div><b>${b}</b><small>${esc(small)}</small></div></div>`).join("")}</div>
    ${about.here ? "" : `<label><input class="hidden" type="checkbox" ${shortcut ? "checked" : ""}><span class="tick">${icon("check", 12, 3)}</span>Put a shortcut on the desktop</label>`}`,
  old ? [[label, "", install], ["Close", "primary", close]] : [["Cancel", "", close], [label, "primary", install]]);
  $("page").querySelector("input")?.addEventListener("change", (e) => { shortcut = e.target.checked; });
}

async function install() {
  busy = true;
  show(`${say(about.age === "older" ? "Updating Hackbook" : "Installing Hackbook", "This takes a few seconds.")}
    <div class="meter wait" role="progressbar" aria-label="Installing"><i></i></div>`, [["Cancel", "", null, true]]);
  try {
    // An update changes no shortcut.
    await invoke("setup_install", { shortcut: about.here ? true : shortcut });
    done();
  } catch (error) {
    show(`${say(error?.title ?? "Hackbook could not be installed", error?.body ?? "Please try again.")}<div class="what">${caution()}<b>${about.here ? "The version on this PC stays" : "Hackbook is not installed yet"}</b></div>`, [["Close", "", close], ["Try Again", "primary", install]]);
  }
  busy = false;
}

function done() {
  show(`${say("Hackbook is ready", `You find it in the Start menu${shortcut || about.here ? "" : ", not on the desktop"}. To remove it, open Apps in the Windows settings.`)}
    <div class="what"><span class="dot good">${icon("check", 16, 3)}</span><b>Version ${esc(about.version)} is installed</b></div>`,
  [["Close", "", close], ["Open Hackbook", "primary", () => invoke("setup_open").catch((e) => { $("page").querySelector("p").textContent = e?.body ?? "Open it from the Start menu."; })]]);
}

/** Not while the files are copied. That is over in a moment, and the Rust side says no too. */
function close() {
  if (!busy) appWindow.close();
}

const LIGHTS = [["Close", "#f0695e", "M1.5 1.5L6.5 6.5M6.5 1.5L1.5 6.5", close], ["Minimise", "#f8bf3c", "M1 4H7", () => appWindow.minimize()]];
$("lights").innerHTML = LIGHTS.map(([label, colour, path]) => `<button aria-label="${label}" style="background:${colour}"><svg width="8" height="8" viewBox="0 0 8 8" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" aria-hidden="true"><path d="${path}"/></svg></button>`).join("");
[...$("lights").children].forEach((b, i) => b.addEventListener("click", LIGHTS[i][3]));

const dark = matchMedia("(prefers-color-scheme: dark)");
const paint = () => { root.dataset.theme = dark.matches ? "dark" : "light"; };
dark.addEventListener("change", paint);
paint();
const float = (on) => root.classList.toggle("floating", on);
event.listen("frame", (e) => float(e.payload)).catch(console.error);
addEventListener("blur", () => root.classList.add("inactive"));
addEventListener("focus", () => root.classList.remove("inactive"));
document.addEventListener("contextmenu", (e) => e.preventDefault());
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") close();
  if (/^f\d+$/i.test(e.key) && !e.altKey || (e.ctrlKey && /^[rpfw+0-]$/.test(e.key))) e.preventDefault();
});

try {
  [about] = await Promise.all([invoke("setup_about"), loadArt(), document.fonts.load("400 13px Inter").catch(() => {})]);
  document.querySelector(".stage").innerHTML = tower(0.46);
  first();
  // Otherwise the picture comes a moment after the window.
  await Promise.all([...document.images].map((img) => img.decode().catch(() => {})));
} catch (error) {
  console.error(error);
  show(say("The setup did not start", "Download Hackbook again, and then try once more."), [["Close", "primary", close]]);
}
float(await invoke("ready"));

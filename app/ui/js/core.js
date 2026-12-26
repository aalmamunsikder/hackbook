// The only file that talks to the Rust side.
const { core, event, window: win } = window.__TAURI__;
const { invoke, Channel } = core;

export const appWindow = win.getCurrentWindow();
export const onFrame = (fn) => event.listen("frame", (e) => fn(e.payload));

/** Somebody wants to close the window while a real stick is made. Rust keeps it open. */
export const onCloseHeld = (fn) => event.listen("stick-is-being-made", fn);

export const ready = () => invoke("ready");
/** True once after the window had to be drawn again. */
export const redrawn = () => invoke("redrawn");
/** What Hackbook can do on this system: {check, build, note, limit}. `note` and `limit` are {title, body} or null. */
export const system = () => invoke("system");
/** The name of a sample PC when the program was started as a demo. */
export const demo = () => invoke("demo");
export const sample = (name) => invoke("sample", { name });
/** "Your Hackintosh". `running`: macOS runs here. `look` gives {macos, release, laptop, specs, facts: [[name, value]], title, text,
 * rows: [{id, icon, title, detail, state: good|bad|open, act: play|look|driver|null}], works, news}, and so does `tell`.
 * `play` gives where the sound goes, or null. */
export const home = {
  running: () => invoke("in_macos"),
  look: () => invoke("look_at_macos"),
  tell: (id, works) => invoke("tell_home", { id, works }),
  play: () => invoke("play_music"),
  quiet: () => invoke("stop_music"),
  /** The first page was closed. */
  greeted: () => invoke("home_greeted"),
  /** The startup files of this PC for the editor and the pages. Gives the frame. macOS can ask for the password first, unless
   * `canOpen` is true. */
  canOpen: () => invoke("home_can_open"),
  openFiles: () => invoke("home_open_files"),
  /** {title, text, ready, newer}, lists of {release, icon, title, text, state: [words, tone] or null, act: openCore|drivers|ready|more|null,
   * more}. Asks Apple, so it can take a minute. */
  updates: () => invoke("home_updates"),
  /** Before an update of macOS: [{title, text, done: true|false|null, at}]. Null: only the person knows. */
  ready: () => invoke("home_ready"),
  /** {wait, look: id or null for the list of words, looks: [{id, name}], text, logs, changes, readOnly}. `set` takes one of {wait}, {look}, {text}, {logs}. */
  startup: () => invoke("home_startup"),
  setStartup: (what) => invoke("home_set_startup", { what }),
  /** [{id, icon, title, detail, found}] */
  tiles: () => invoke("home_tiles"),
  /** {id, name, icon, title, text, night: [{at, title, detail, icon, alone}], slept, cards: [{icon, title, text, button, act}], steps, asks} */
  repair: (id) => invoke("home_repair", { id }),
  change: (id, change) => invoke("home_change", { id, change }),
  changeDrive: (id) => invoke("home_change_drive", { id }),
  solved: (id, works) => invoke("home_solved", { id, works }),
  /** {drive, list: [{id, title, at, started}], stick: {name, same} or null, on_stick}. The first one is in use and has no id. */
  backups: () => invoke("home_backups"),
  updateStick: () => invoke("home_update_stick"),
  /** The name of the folder, or null if the person closes the dialog. */
  exportFiles: () => invoke("home_export"),
  /** A page of System Settings: updates, energy, sound, network or displays. */
  settings: (page) => invoke("home_settings", { page }),
  patcher: () => invoke("home_patcher"),
};
/** Looks at this PC. */
export const check = () => invoke("check");
/** The same PC again, after the person said what kind it is: laptop, desktop, miniPc or allInOne. */
export const tellShape = (pc, shape) => invoke("tell_shape", { pc, shape });
/** What to ask before this number of cores is used: {title, body}, or null. */
export const coresInDoubt = (pc, cores) => invoke("cores_in_doubt", { pc, cores });
/** The same PC again, after the person said how many real cores it has. An impossible number is an error with a text,
 * and so is a doubtful one unless they are `sure`. */
export const tellCores = (pc, cores, sure) => invoke("tell_cores", { pc, cores, sure });
/** The same PC again, after the person chose the graphics for macOS: an id of `displays`. */
export const tellDisplay = (pc, display) => invoke("tell_display", { pc, display });
/** [{title, body}] to ask before this version goes on this drive. */
export const questions = (pc, release, drive) => invoke("questions", { pc, release, drive });
/** Ids of the alternatives in the last finished files for this PC and version, also from before a restart. */
export const triesSoFar = (pc, release) => invoke("tries_so_far", { pc, release });
/** The newest finished files for this PC: {release, name, made, drive, edited, on_drive, advice}, or null.
 * `on_drive`: the installer drive that was made last has exactly these. */
export const lastFiles = (pc, onDrive = false) => invoke("last_files", { pc, onDrive });
/** The install guide. For a real PC it reads the finished files first, and fails with a text if they are gone. */
export const guide = (pc, release, drive, whole = null) => invoke("guide", { pc, release, drive, whole });

/** The page about the USB ports: {title, body, saved, rows: [{title, detail, state}], found, expected, live: {title,
 * detail}, status, enough, ask}, or null if there is nothing to check. `again`: look anew, not at the saved result. */
export const ports = (pc, again) => invoke("ports", { pc, again });
/** The same as soon as something is plugged in or pulled out, or after a few seconds. Null if no check is open. */
export const waitForPorts = () => invoke("wait_for_ports");
/** Saves what was found. The next startup files use it. */
export const keepPorts = (pc) => invoke("keep_ports", { pc });
/** The next startup files get the general set-up. True if there was a saved result, which is gone then. */
export const skipPorts = (pc) => invoke("skip_ports", { pc });

/** What to say before macOS is downloaded: {here, title, body, size, licence, agree, agreed, online, whole}. `online` and
 * `whole` are the two ways to install. `whole` is null if there is only one: {title, body, here, size, about, best}. */
export const aboutMacos = (pc, release) => invoke("about_macos", { pc, release });
export const showMacos = () => invoke("show_macos");
/** {title, body, list, hidden, problem}. Without a PC the sticks of the demo. The first call for a PC, version and
 * drive begins to watch: a stick that was plugged in before it has to be plugged in again. `external`: the setting for
 * external hard drives and SSDs. */
export const sticks = (pc, release, drive, external) => invoke("sticks", { pc, release, drive, external });
/** The same again as soon as a drive comes or goes, or after a few seconds. Null if the page was closed. */
export const waitForSticks = () => invoke("wait_for_sticks");
export const closeSticks = () => invoke("close_sticks");
/** What is on one stick. Comes before every confirmation. It fails with {kind, title, body}. */
export const lookAtStick = (id) => invoke("look_at_stick", { id });
export const mayErase = (id, typed, saved) => invoke("may_erase", { id, typed, saved });
/** What to say if Hackbook ended while it made a stick: {title, body} or null. Only once. */
export const lastStick = () => invoke("last_stick");
/** False if a stick is at a point where it can't be stopped. */
export const stop = () => invoke("stop");
/** What the Settings sheet shows: {version, downloads: "859 MB" or null, files, serial}. */
export const keptHere = (pc) => invoke("kept_here", { pc });
/** How an AI agent gets to Hackbook: {claude_code, codex, command, json}, texts to copy. Null if the program for it is not here. */
export const forAgents = () => invoke("for_agents");
/** The number of a newer Hackbook, or null. `known` is the last answer. `ask`: ask GitHub, not only compare. */
export const newerVersion = (known, ask) => invoke("newer_version", { known, ask });
export const showNewerVersion = () => invoke("show_newer_version");
export const deleteDownloads = () => invoke("delete_downloads");
/** The next startup files get a new one. False if there was none yet. */
export const newSerialNumber = (pc) => invoke("new_serial_number", { pc });
export const showBuilds = () => invoke("show_builds");
export const saveReport = (pc) => invoke("save_report", { pc });
export const openReport = () => invoke("open_report");

/** The editor for startup files. A frame is {title, sub, own, canUndo, canRedo, changes, readOnly, version, model,
 * drivers, findings: [{id, level, title, text, fix, get, open}], updates}. A page is {title, note, crumbs, groups, entry,
 * exists}: `Page` in engine/efi/src/view.rs. Everything fails with {title, body}. */
export const editor = {
  places: () => invoke("editor_places"),
  openOwn: (id) => invoke("editor_open_own", { id }),
  /** The files for exactly these. Null if they are gone. */
  openMade: (pc, release, drive) => invoke("editor_open_made", { pc, release, drive }),
  /** Asks for a folder. Null if the person closes the dialog, else {frame} or {broken: {title, body, versions}}. */
  openFolder: () => invoke("editor_open_folder"),
  /** Puts an earlier version of the broken files back. Gives the frame. */
  repair: (id) => invoke("editor_repair", { id }),
  close: () => invoke("editor_close"),
  /** `ask` is {section}, {path}, {search}, or null for only the frame. */
  page: (ask, reveal) => invoke("editor_page", { ask, reveal }),
  /** `Edit` in engine/efi/src/edit.rs, such as {do: "set", path, to}. */
  edit: (edit) => invoke("editor_edit", { edit }),
  undo: () => invoke("editor_undo"),
  redo: () => invoke("editor_redo"),
  /** Files from this computer. `list` is kexts, tables, drivers or tools. False if the person closes the dialog. */
  add: (list) => invoke("editor_add", { list }),
  /** Picks an OEM dmar.aml, patches it surgically for AppleVTD, and adds SSDT-DMAR.aml to the open EFI. */
  patchDmar: (keepIgpuRmrr = true) => invoke("editor_patch_dmar", { keepIgpuRmrr }),
  /** What Hackbook can download: [{file, name, version, note, versions, here}]. */
  drivers: (list) => invoke("editor_drivers", { list }),
  /** `files` as in the list, such as "Lilu.kext". */
  getDrivers: (files) => invoke("editor_get_drivers", { files }),
  /** All drivers with a newer version, or only this one. */
  updateDrivers: (file) => invoke("editor_update_drivers", { file }),
  /** The newest OpenCore, saved at once: {from, to, place, drive, saved, before, steps, restart, left}. `saved` is null if its check found something. */
  updateOpenCore: () => invoke("editor_update_opencore"),
  stopGetting: () => invoke("editor_stop_getting"),
  /** {changes: [{title, place, before, after}], check, stops, own, mark}. Can download the check program. */
  review: () => invoke("editor_review"),
  /** `mark` is from the review: nothing else can be saved. {title, body, frame, used}. `used`: {release, edited} if the other pages use these files. */
  save: (mark) => invoke("editor_save", { mark }),
  versions: () => invoke("editor_versions"),
  restore: (id) => invoke("editor_restore", { id }),
  show: () => invoke("editor_show"),
};

/** What works in the finished macOS. `list` and `tell` give {name, pc, checks: [{id, icon, title, detail, ask, answer}], works, left, done, ready}. */
export const after = {
  list: (pc, release, drive) => invoke("after", { pc, release, drive }),
  /** `works` is null if something was changed, so that it has to be tried again. */
  tell: (pc, release, drive, id, works) => invoke("tell_after", { pc, release, drive, id, works }),
  /** The person has done the steps for the graphics in macOS. */
  graphicsDone: (pc, release, drive) => invoke("graphics_done", { pc, release, drive }),
  /** What helps: {id, name, title, text, tried, about, waiting, cards, steps}. */
  fix: (pc, release, drive, id) => invoke("fix_after", { pc, release, drive, id }),
  /** OpenCore in the start list of this PC: "done", {ready: {title, text, steps}}, or {several: [{id, drive, systems}]} to choose from. */
  startList: (pc, release, drive, step, place) => invoke("change_start_list", { pc, release, drive, step, place }),
  /** What another number for the sound would change on the drive with this id. */
  planSound: (id, number) => invoke("plan_sound", { id, number }),
  putSound: (pc, release, drive, number) => invoke("put_sound", { pc, release, drive, number }),
};

/** After a start from the installer drive: src-tauri/src/why.rs. Everything that reads or changes a drive fails with {title, body}. */
export const starts = {
  /** The last installer drive, if nobody has said yet how it went: {release, name, pc, drive, size, made}, or null. */
  returning: () => invoke("returning"),
  macosRuns: () => invoke("macos_runs"),
  /** Hackbook does not ask about that drive any more. Nothing on it changes. */
  forget: () => invoke("start_over"),
  /** Connected drives with startup files or logs: {drives: [{id, name, detail}], one}. `one` is the id if only one can be meant. */
  drives: () => invoke("start_drives"),
  /** The same as soon as a drive has come or gone, or after a few seconds. */
  waitForDrive: () => invoke("wait_for_drive"),
  /** The id of a drive that the person chooses in a dialog, or null. */
  chooseDrive: () => invoke("choose_drive"),
  /** What the page "Why it stopped" shows: `Why` in desk/src/why/words.rs. */
  why: (id) => invoke("why_it_stopped", { id }),
  /** {title, lines: [{number, text}]} */
  log: () => invoke("start_log"),
  /** What "repair" or a try would change: {title, body, changes: [{title, detail}]}. Can download. Nothing is changed yet. */
  plan: (change, helped) => invoke("plan_change", { change, helped }),
  stopPlan: () => invoke("stop_plan"),
  /** Makes the change that was planned last: {drive, title, body, steps, restart, undo}. */
  change: () => invoke("make_change"),
  undo: () => invoke("undo_change"),
};

/** Starts a job. `on` receives {kind: "tasks" | "progress" | "now" | "failed" | "finished", data}. A sample PC only
 * sends the first two. "now" is {task, part, title, detail, amount, left, can_stop}, "failed" is {kind, title, body,
 * stopped, stick, by_hand}, and "finished" is what the page after the job shows. */
function job(command, args, on) {
  const events = new Channel();
  events.onmessage = on;
  return invoke(command, { ...args, events });
}
/** `tries`: every alternative that the new files should use, not only the new one. `pictures` and `logs`: the settings of the person. */
export const build = (pc, release, drive, agreed, tries, { pictures, logs }, on) => job("build", { pc, release, drive, agreed, tries, pictures, logs }, on);
/** Opens the folder with the files for exactly these: "shown" or "gone". Without a drive, the folder that was found last. */
export const showFiles = (pc, release, drive) => invoke("show_files", { pc, release, drive });
/** `whole`: all of macOS, for an installation without internet. `agreed`: the person has pressed the button of the notice
 * about Apple's licence. */
export const getMacos = (pc, release, whole, agreed, on) => job("get_macos", { pc, release, whole, agreed }, on);
/** `how` is "erase", "update" or "repair". */
export const write = (id, { typed, saved, how }, on) => job("write", { id, typed, saved, how }, on);
/** After the window was drawn again: the events of the stick that is or was made. False if there was none. */
export const watchStick = (on) => job("watch_stick", {}, on);

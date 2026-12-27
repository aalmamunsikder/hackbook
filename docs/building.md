# Build and test

## Requirements

- Linux, Windows or macOS 10.15 and newer (Intel). On a real PC with Windows, checking and building were tried, but writing a stick was not ([what was tried](tested.md)).
- [Rust](https://rustup.rs/), a current stable version. Built with 1.93.
- On Linux: a C compiler, GTK 3 and WebKitGTK 4.1 with their developer files. UDisks2 and polkit to write drives; most desktops have them.
- On Windows: the "Desktop development with C++" part of the Visual Studio Build Tools. WebView2 is already in Windows 11 and in current Windows 10.

Ubuntu and Debian:

```bash
sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev
```

There is no Node.js and no build step for the window. It is plain HTML, CSS and JavaScript that Rust puts into the program.

## Build

```bash
git clone https://github.com/aalmamunsikder/hackbook.git
```

```bash
cd hackbook/app
```

All other commands run in this folder.

```bash
cargo build --release -p hackbook -p hackbook-cli
```

You get `target/release/hackbook` and `target/release/hackbook-cli`. Keep both in one folder, because the window looks for the other one there. Start the window with:

```bash
./target/release/hackbook
```

GitHub builds every change for Windows, Linux and macOS. The packages are under "Artifacts" of each [run](https://github.com/aalmamunsikder/hackbook/actions), for people who are signed in there.

## Try it without risk

```bash
HACKBOOK_DEMO=ready cargo run -p hackbook
```

This is a made-up PC. Nothing is downloaded, built or written.

## Test

| What | Command | Needs |
|---|---|---|
| The engine and the app | `cargo test --workspace` | |
| A whole agent session | `python3 tests/agent.py --binary target/debug/hackbook-cli` | Internet the first time |
| A whole drive on Windows | `cargo test -p hackbook-usb --test windows_drive` | Administrator rights, and `HACKBOOK_TEST_DISK` with a folder for a disk in a file |
| The real window | `python3 tests/drive.py --jobs 4` | `Xvfb`, `WebKitWebDriver`, internet the first time |
| One part of the window | `python3 tests/drive.py real-tower layout` | the same |
| The list of reports from real PCs | `python3 tests/test_reports.py` | |
| The daily check of the driver downloads | `python3 tests/test_drivers.py` | |

Build the programs before the agent session and the window tests. The window tests take several minutes, use made-up PCs and drives, and save pictures of every page. They never touch a real drive.

On Ubuntu and Debian, `WebKitWebDriver` is in the package `webkitgtk-webdriver`, or `webkit2gtk-driver` in older versions.

## Switches for tests

| Variable | What it does |
|---|---|
| `HACKBOOK_DEMO=ready` | A made-up PC, and every step is only played |
| `HACKBOOK_ROOT` | Reads the hardware from this folder instead of `/` |
| `HACKBOOK_DRIVES` | Folders that stand for connected drives |
| `HACKBOOK_STICKS` | Made-up sticks, see `tests/drive.py` |
| `HACKBOOK_OPENCORE` | An unpacked OpenCore for the tests that look into the real program |

#!/bin/sh
# Made by Hackbook. Open this file in macOS with a double click.
# It gets the newest Hackbook for macOS from its page on GitHub, checks it, puts it into Applications and opens it.
# The startup files and everything else on this stick are not touched.
# The shell reads everything between { and } before it starts. A file that was cut short does nothing.
{
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
PLIST=/usr/libexec/PlistBuddy
FROM=https://github.com/aalmamunsikder/hackbook/releases/latest/download
APP=Hackbook.app
ID=dev.hackbook.desktop

# Each word in quotes is a line of its own.
say() { printf '%s\n' "$@"; }
work=""
clean() { [ -z "$work" ] || rm -rf "$work"; }
stop() {
  say "" "$1"
  [ -z "$2" ] || say "$2"
  clean
  exit 1
}
get() { curl -fL --proto '=https' --proto-redir '=https' --retry 3 "$@"; }
version() { "$PLIST" -c "Print :CFBundleShortVersionString" "$1/Contents/Info.plist" 2>/dev/null; }

say "" "Hackbook for macOS" ""
[ "$(uname)" = Darwin ] || stop "This only works in macOS."
[ "$(id -u)" != 0 ] || stop "Open this file with a double click, not with sudo."
system=$(sw_vers -productVersion)
major=${system%%.*}
rest=${system#*.}
minor=${rest%%.*}
if [ "$major" -lt 10 ] || { [ "$major" = 10 ] && [ "$minor" -lt 15 ]; }; then
  stop "Hackbook needs macOS Catalina 10.15 or newer." "Here you can use Hackbook in Windows or Linux on this PC."
fi

# Some accounts can't change the folder for everybody. They have one of their own.
into=/Applications
[ -w "$into" ] || into="$HOME/Applications"
mkdir -p "$into" || stop "The folder Applications can't be used."
here="$into/$APP"

work=$(mktemp -d "${TMPDIR:-/tmp}/hackbook.XXXXXX") || stop "macOS has no room for the download."
trap 'clean; exit 1' HUP INT TERM
if ! get -s -o "$work/sums" "$FROM/SHA256SUMS.txt"; then
  if [ -d "$here" ]; then
    say "There is no internet, so this is the Hackbook that you have already."
    open "$here"
    clean
    exit 0
  fi
  stop "The download did not start." "Check the internet and open this file once more."
fi
# One line for each file: its checksum, two spaces and its name.
line=$(grep -E '^[0-9a-f]{64}  Hackbook-[0-9.]+-macos-x64\.zip$' "$work/sums" | head -n 1)
[ -n "$line" ] || stop "The newest Hackbook has no version for macOS." "Look at github.com/aalmamunsikder/hackbook."
sum=${line%% *}
file=${line##* }
new=${file#Hackbook-}
new=${new%-macos-x64.zip}

if [ -d "$here" ] && [ "$(version "$here")" = "$new" ]; then
  say "You have the newest Hackbook already."
  open "$here" || stop "Hackbook does not open."
  clean
  exit 0
fi
if pgrep -x hackbook >/dev/null 2>&1; then
  stop "Hackbook is open." "Quit it, and open this file once more to get the newest one."
fi

say "Getting Hackbook $new from GitHub." ""
get -# -o "$work/$file" "$FROM/$file" || stop "The download stopped." "Check the internet and open this file once more."
[ "$(shasum -a 256 "$work/$file" | cut -d ' ' -f 1)" = "$sum" ] || stop "The download is damaged, so it was removed." "Open this file once more."
ditto -x -k "$work/$file" "$work/new" || stop "The download could not be unpacked." "There may be too little room on the drive."
[ "$("$PLIST" -c "Print :CFBundleIdentifier" "$work/new/$APP/Contents/Info.plist" 2>/dev/null)" = "$ID" ] || stop "The download is not Hackbook, so it was removed."
codesign --verify --deep "$work/new/$APP" 2>/dev/null || stop "The download is damaged, so it was removed." "Open this file once more."

# The old one stays until the new one is there.
rm -rf "$into/.$APP.new"
ditto "$work/new/$APP" "$into/.$APP.new" || { rm -rf "$into/.$APP.new"; stop "Hackbook could not be copied to Applications." "There may be too little room on the drive."; }
if [ -d "$here" ]; then
  mv "$here" "$work/old" || { rm -rf "$into/.$APP.new"; stop "The old Hackbook could not be replaced." "It is still there. Put it into the trash and open this file once more."; }
fi
mv "$into/.$APP.new" "$here" || { [ ! -d "$work/old" ] || mv "$work/old" "$here"; stop "Hackbook could not be copied to Applications."; }
clean
open "$here" || stop "Hackbook does not open." "Open it in the folder Applications."
say "" "Hackbook $new is in Applications now, and it is open. You can close this window." ""
exit 0
}

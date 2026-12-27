#!/bin/sh
# Made by Hackbook. Open this file in macOS with a double click, once macOS is installed.
# It gets the graphics driver of this PC from its authors, checks it, and opens it.
# Afterwards it changes the startup files on this stick where the driver needs it. Nothing else is touched.
# The shell reads everything between { and } before it starts. A file that was cut short does nothing.
{
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
PLIST=/usr/libexec/PlistBuddy

KIND='@KIND@'
NAME='@NAME@'
URL='@URL@'
SIZE='@SIZE@'
SUM='@SUM@'
FILE='@FILE@'
WAITING='@WAITING@'

# Each word in quotes is a line of its own.
say() { printf '%s\n' "$@"; }
stop() {
  say "" "$1"
  [ -z "$2" ] || say "$2"
  exit 1
}
# Waits for Return. "yes" is the only answer that counts.
ask() {
  printf '%s ' "$1"
  read -r answer || answer=""
  [ "$answer" = yes ] || [ "$answer" = Yes ] || [ "$answer" = YES ]
}

say "" "Hackbook: set up the graphics" ""
[ "$(uname)" = Darwin ] || stop "This only works in macOS."
[ "$(id -u)" != 0 ] || stop "Open this file with a double click, not with sudo."
from=$(cd "${0%/*}" 2>/dev/null && pwd) || stop "The stick can't be read."
config="$from/EFI/OC/config.plist"
[ -r "$config" ] || stop "The startup files on the stick can't be read." "If macOS asks whether Terminal may open the stick, choose Allow or OK."

# Changes in the startup files that are right only with the driver.
finish() {
  new="$from/EFI/OC/config.new"
  cp "$config" "$new" 2>/dev/null || stop "The stick can't be written." "Take it out, plug it in again and open this file once more."
  at=0
  while comment=$("$PLIST" -c "Print :Kernel:Block:$at:Comment" "$new" 2>/dev/null); do
    if [ "$comment" = "$WAITING" ] && [ "$("$PLIST" -c "Print :Kernel:Block:$at:Enabled" "$new")" != true ]; then
      "$PLIST" -c "Set :Kernel:Block:$at:Enabled true" "$new" || { rm -f "$new"; stop "The startup files could not be changed." "Nothing was changed."; }
    fi
    at=$((at + 1))
  done
  key=":NVRAM:Add:7C436110-AB2A-4BBB-A880-FE41995C9F82:boot-args"
  old=$("$PLIST" -c "Print $key" "$new" 2>/dev/null)
  args=""
  for one in $old; do
    case "$one" in
      -radvesa | -amd_no_dgpu_accel) ;;
      *) args="$args $one" ;;
    esac
  done
  args=${args# }
  # Nobody knows if an empty line can be written, so a harmless option takes the place of the last one. It shows nothing.
  [ -n "$args" ] || args=keepsyms=1
  if [ -n "$old" ] && [ "$args" != "$old" ]; then
    "$PLIST" -c "Set $key $args" "$new" || { rm -f "$new"; stop "The startup files could not be changed." "Nothing was changed."; }
  fi
  plutil -lint "$new" >/dev/null 2>&1 || { rm -f "$new"; stop "The changed startup files are not right, so the old ones stay."; }
  if cmp -s "$config" "$new"; then
    rm -f "$new"
  else
    mv -f "$new" "$config" || stop "The startup files could not be changed." "Make the stick again with Hackbook."
    sync
    say "" "The startup files on the stick now fit the driver."
    say "If you have used \"Start without the stick\" before, open it again after the restart."
  fi
}

if [ "$KIND" = web ] && [ "$(sw_vers -buildVersion)" != 17G14042 ]; then
  stop "NVIDIA's driver fits only the newest High Sierra." "Open the App Store, install every update there, and open this file once more."
fi

folder="$HOME/Downloads"
mkdir -p "$folder" || stop "The folder Downloads can't be used."
file="$folder/$FILE"
# NVIDIA names no checksum, so its own signature has to do.
right() {
  [ -f "$file" ] || return 1
  if [ "$KIND" = web ]; then
    [ "$(stat -f %z "$file" 2>/dev/null)" = "$SIZE" ] && pkgutil --check-signature "$file" 2>/dev/null | grep -q "NVIDIA Corporation"
  else
    [ "$(shasum -a 256 "$file" 2>/dev/null | cut -d ' ' -f 1)" = "$SUM" ]
  fi
}
if ! right; then
  say "This gets $NAME ($((SIZE / 1000000)) MB). It comes from its authors, not from Hackbook." ""
  if [ -f "$file" ] && [ "$(stat -f %z "$file" 2>/dev/null || echo 0)" -ge "$SIZE" ]; then
    stop "In Downloads is another file with the name $FILE." "Put it into the trash, and open this file once more."
  fi
  # Goes on where it stopped the last time.
  curl -fL --proto '=https' --proto-redir '=https' --retry 5 -C - -o "$file" "$URL" ||
    stop "The download stopped." "Check the internet and open this file once more. It goes on where it stopped."
  right || { rm -f "$file"; stop "The download is damaged, so it was removed." "Open this file once more."; }
fi

case "$KIND" in
  xe)
    say "" "The installer opens now. Follow it to the end. Don't restart yet."
    open "$file" || stop "The installer does not open."
    ;;
  web)
    say "" "The installer opens now. Follow it to the end. Don't restart yet."
    say "If macOS says that something was blocked, open System Preferences, then Security & Privacy, and choose Allow."
    open "$file" || stop "The installer does not open."
    ;;
  nvidia)
    into="$folder/Hackbook NVIDIA driver"
    rm -rf "$into"
    mkdir -p "$into" && tar -xzf "$file" -C "$into" || stop "The driver could not be unpacked." "There may be too little room on the drive."
    say "" "A second window opens now. It asks for your password, and you see nothing while you type it."
    say "It asks a few more things. Press Return each time to take the usual answer. Don't restart yet."
    open "$into/pkgroot/Install.command" || stop "The installer does not open."
    ;;
  patches)
    say "" "The installer opens now. Follow it to the end."
    say "Then open the app OpenCore Legacy Patcher. Choose Post-Install Root Patch, and then Start Root Patching."
    say "Never choose Build and Install OpenCore there. It is for Macs and would replace your startup files."
    say "When it asks to restart, choose Ignore and come back to this window."
    open "$file" || stop "The installer does not open."
    ;;
esac
say ""

ask "Is everything installed, without an error? Type yes and press Return:" ||
  stop "Nothing on the stick was changed." "Open this file once more when the driver is installed."
finish
say "" "Done. Restart now, and choose the stick again when the PC starts." ""
exit 0
}

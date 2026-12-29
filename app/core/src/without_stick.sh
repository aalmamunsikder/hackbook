#!/bin/sh
# Made by Hackbook. Open this file in macOS with a double click, when macOS runs well.
# It copies the startup files from this stick to the small start area (EFI) of the drive with macOS,
# so that the PC starts without the stick. macOS and your files are not touched.
# The shell reads everything between { and } before it starts. A file that was cut short does nothing.
{
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
PLIST=/usr/libexec/PlistBuddy
MARK=hackbook.txt

# Each word in quotes is a line of its own.
say() { printf '%s\n' "$@"; }

# Until the first file is written, nothing has changed.
state="Nothing was changed."
stop() {
  say "" "$1"
  [ -z "$2" ] || say "$2"
  say "$state"
  exit 1
}

# One value from a list that diskutil has written.
value() { "$PLIST" -c "Print :$2" "$1" 2>/dev/null; }

# Changes one number in a copy of the settings, but only if it still is what Hackbook wrote.
tune() {
  [ "$(value "$1" "$2")" = "$3" ] || return 0
  "$PLIST" -c "Set :$2 $4" "$1" >/dev/null 2>&1
  [ "$(value "$1" "$2")" = "$4" ]
}

say ""
say "Hackbook: start macOS without the stick"
say ""

[ "$(uname)" = Darwin ] || stop "This only works in macOS."
from=$(cd "${0%/*}" 2>/dev/null && pwd) || stop "The stick can't be read."
for file in EFI/OC/OpenCore.efi EFI/OC/config.plist EFI/BOOT/BOOTx64.efi; do
  [ -r "$from/$file" ] || stop "The startup files on the stick can't be read." "If macOS asks whether Terminal may open the stick, choose Allow or OK. Otherwise make the stick again with Hackbook."
done

if [ "$(id -u)" != 0 ]; then
  say "This copies the startup files from the stick to the drive that macOS is on."
  say "macOS asks for your password. You see nothing while you type it. Then press Return."
  say ""
  exec sudo /bin/sh "$0"
fi

work=$(mktemp -d /tmp/hackbook.XXXXXX) || stop "macOS has no room for a small file."
place=""
mine=""
clean() {
  if [ -n "$mine" ]; then
    sync
    for one in $mine; do diskutil unmount "$one" >/dev/null 2>&1; done
  fi
  rm -rf "$work"
}
trap clean EXIT
trap 'exit 1' HUP INT TERM

info() { diskutil info -plist "$1" >"$work/$2" 2>/dev/null || stop "macOS did not say which drive it is on."; }

# The partition with macOS. With APFS it is below the disk that macOS shows.
info / root
if [ "$(value "$work/root" FilesystemType)" = apfs ]; then
  container=$(value "$work/root" ParentWholeDisk)
  diskutil apfs list -plist >"$work/apfs" 2>/dev/null
  n=0
  store=""
  while found=$(value "$work/apfs" "Containers:$n:ContainerReference") && [ -n "$found" ]; do
    if [ "$found" = "$container" ]; then
      store=$(value "$work/apfs" "Containers:$n:PhysicalStores:0:DeviceIdentifier")
      [ -z "$(value "$work/apfs" "Containers:$n:PhysicalStores:1:DeviceIdentifier")" ] || stop "macOS is on two drives at once. Hackbook can't do this for you."
    fi
    n=$((n + 1))
  done
else
  store=$(value "$work/root" DeviceIdentifier)
fi
[ -n "$store" ] || stop "macOS did not say which drive it is on."
info "$store" store
disk=$(value "$work/store" ParentWholeDisk)
info "$from" stick
[ -n "$disk" ] || stop "macOS did not say which drive it is on."
stick=$(value "$work/stick" ParentWholeDisk)
[ "$disk" != "$stick" ] || stop "macOS and these startup files are on the same drive already."

info "$disk" disk
name=$(value "$work/disk" MediaName)
say "The drive with macOS: ${name:-$disk}"

# The system that has a folder like this. Folders of PC makers have no name here.
system() {
  case $(printf %s "$1" | tr '[:upper:]' '[:lower:]') in
    microsoft) echo Windows ;;
    ubuntu | ubuntu[-_\ ]*) echo Ubuntu ;;
    fedora | fedora[-_\ ]*) echo Fedora ;;
    debian | debian[-_\ ]*) echo Debian ;;
    opensuse | opensuse[-_\ ]*) echo openSUSE ;;
    arch | arch[-_\ ]*) echo "Arch Linux" ;;
    manjaro | manjaro[-_\ ]*) echo Manjaro ;;
    linuxmint | linuxmint[-_\ ]*) echo "Linux Mint" ;;
    pop_os | pop_os[-_\ ]* | pop | pop[-_\ ]*) echo "Pop!_OS" ;;
    nixos | nixos[-_\ ]*) echo NixOS ;;
    endeavouros | endeavouros[-_\ ]*) echo EndeavourOS ;;
    centos | centos[-_\ ]*) echo CentOS ;;
    redhat | redhat[-_\ ]*) echo "Red Hat" ;;
    rocky | rocky[-_\ ]*) echo "Rocky Linux" ;;
    almalinux | almalinux[-_\ ]*) echo AlmaLinux ;;
    kali | kali[-_\ ]*) echo "Kali Linux" ;;
    zorin | zorin[-_\ ]*) echo "Zorin OS" ;;
    elementary | elementary[-_\ ]*) echo "elementary OS" ;;
    neon | neon[-_\ ]*) echo "KDE neon" ;;
    tuxedo | tuxedo[-_\ ]*) echo "TUXEDO OS" ;;
    parrot | parrot[-_\ ]*) echo "Parrot OS" ;;
    garuda | garuda[-_\ ]*) echo "Garuda Linux" ;;
    cachyos | cachyos[-_\ ]*) echo CachyOS ;;
    void | void[-_\ ]*) echo "Void Linux" ;;
    gentoo | gentoo[-_\ ]*) echo Gentoo ;;
    steamos | steamos[-_\ ]*) echo SteamOS ;;
    mageia | mageia[-_\ ]*) echo Mageia ;;
    linux | linux[-_\ ]* | grub | grub[-_\ ]* | systemd | refind | limine) echo Linux ;;
  esac
}

# Adds the systems of the start area "$1" to the list in "others", each one once.
others=""
add_systems() {
  for old in "$1/EFI"/*; do
    [ -d "$old" ] || continue
    one=$(system "${old##*/}")
    case ", $others, " in
      *", $one, "*) one="" ;;
    esac
    [ -z "$one" ] || others="${others:+$others, }$one"
  done
}
# systemd's program is beside the folder of the Linux that uses it.
only_names() {
  case ", $others, " in
    *", Linux, "*) ;;
    *) return ;;
  esac
  rest=$(printf %s ", $others, " | sed -e 's/, Linux, /, /' -e 's/^, //' -e 's/, $//')
  case $rest in
    "" | Windows) ;;
    *) others=$rest ;;
  esac
}

# The folder BOOT has what a PC starts if nobody told it more. It is ours only if its program looks for OpenCore, and if
# nobody else has a file in it.
is_ours() {
  [ -d "$1" ] || return 0
  for file in "$1"/* "$1"/.[!.]*; do
    [ -e "$file" ] || continue
    case ${file##*/} in
      ._* | .DS_Store) ;;
      *) [ -e "$from/EFI/BOOT/${file##*/}" ] || return 1 ;;
    esac
  done
  [ ! -e "$1/BOOTx64.efi" ] || LC_ALL=C tr -d '\000' <"$1/BOOTx64.efi" | LC_ALL=C grep -aq 'OpenCore[.]efi'
}

# Its start area. Windows beside macOS often means that there are two of them: the one of Windows is small, so macOS got
# one of its own. The best is one that has our files already, then the one that nobody else uses, and then the one with the
# most room. Another start program for macOS stays, because somebody chose it.
diskutil list -plist "$disk" >"$work/list" 2>/dev/null
n=0
seen=""
best=0
foreign=""
while found=$(value "$work/list" "AllDisksAndPartitions:0:Partitions:$n:DeviceIdentifier") && [ -n "$found" ]; do
  kind=$(value "$work/list" "AllDisksAndPartitions:0:Partitions:$n:Content")
  n=$((n + 1))
  [ "$kind" = EFI ] || continue
  seen=yes
  info "$found" area
  at=$(value "$work/area" MountPoint)
  if [ -z "$at" ]; then
    diskutil mount "$found" >/dev/null 2>&1 || continue
    mine="$mine $found"
    info "$found" area
    at=$(value "$work/area" MountPoint)
  fi
  [ -n "$at" ] && [ "$at" != / ] && [ -d "$at" ] || continue
  add_systems "$at"
  room=$(df -k "$at" | awk 'END { print $4 }')
  [ "$((room))" -ge 0 ] 2>/dev/null || room=0
  if [ -f "$at/EFI/$MARK" ]; then
    worth=3000000000
  else
    for old in OC CLOVER; do
      [ ! -e "$at/EFI/$old" ] || foreign=$old
    done
    worth=$((room + 1))
    # With room for the files, a place of its own is better than a larger one.
    if [ "$room" -gt 102400 ] && is_ours "$at/EFI/BOOT" && [ ! -d "$at/EFI/Microsoft" ]; then
      worth=$((room + 1000000000))
    fi
  fi
  if [ "$worth" -gt "$best" ]; then
    best=$worth
    place=$at
  fi
done
only_names
[ -n "$seen" ] || stop "The drive with macOS has no start area." "This happens if it was erased with another scheme than GUID Partition Map. Keep using the stick."
[ -n "$place" ] || stop "macOS can't open the start area of the drive." "Keep using the stick."
to=$place/EFI
[ -z "$foreign" ] || [ -f "$to/$MARK" ] || stop "Another start program for macOS is on this drive: $foreign" "Hackbook did not put it there, so it stays as it is. Keep using the stick."

# Whether a partition of this PC can have Windows on it. The files that start Windows stay on the start area when Windows
# itself is erased, and then the PC goes on starting them. That ends with a blue screen.
may_be_windows() {
  size=$(value "$work/all" "$1:Size")
  [ "$((size))" -le 0 ] 2>/dev/null || [ "$((size))" -ge 16000000000 ] 2>/dev/null || return 1
  diskutil info -plist "$2" >"$work/part" 2>/dev/null || return 0
  case $(value "$work/part" FilesystemType) in
    exfat | msdos | hfs | apfs) return 1 ;;
  esac
  # macOS reads the drives of Windows, but not the encrypted ones.
  at=$(value "$work/part" MountPoint)
  [ -n "$at" ] && [ -d "$at" ] && [ ! -d "$at/Windows/System32" ] && return 1
  return 0
}
has_windows() {
  diskutil list -plist >"$work/all" 2>/dev/null || return 0
  [ -n "$(value "$work/all" AllDisksAndPartitions:0:DeviceIdentifier)" ] || return 0
  d=0
  while whole=$(value "$work/all" "AllDisksAndPartitions:$d:DeviceIdentifier") && [ -n "$whole" ]; do
    all=AllDisksAndPartitions:$d
    d=$((d + 1))
    [ "$whole" != "$stick" ] || continue
    # A drive without partitions that macOS knows, for example one that is encrypted as a whole.
    [ -n "$(value "$work/all" "$all:Content")" ] || return 0
    p=0
    while part=$(value "$work/all" "$all:Partitions:$p:DeviceIdentifier") && [ -n "$part" ]; do
      case $(value "$work/all" "$all:Partitions:$p:Content") in
        Microsoft?Basic?Data | Windows* | *LDM* | *Storage?Spaces* | "") may_be_windows "$all:Partitions:$p" "$part" && return 0 ;;
      esac
      p=$((p + 1))
    done
  done
  return 1
}

ask() {
  printf '%s' "$1"
  answer=""
  read -r answer
  case $answer in
    yes | Yes | YES | y | Y) return 0 ;;
  esac
  return 1
}

OLD=hackbook-old
aside=""
if [ -e "$to/$OLD/Microsoft" ] && [ ! -e "$to/Microsoft" ]; then
  say "The old start files of Windows are in the folder EFI/$OLD on this drive."
elif [ -d "$to/Microsoft" ] && [ ! -e "$to/$OLD" ] && ! has_windows; then
  say "" "This drive has old files that start Windows, but Hackbook sees no Windows on this PC any more."
  say "They can lead to a blue screen when you start without the stick. Hackbook can put them into"
  say "the folder EFI/$OLD on the same drive. Nothing is deleted. If you do use Windows on this PC, type no."
  ask "Put the old files of Windows aside? Type yes or no and press Return: " && aside=yes
  say ""
fi
if [ -n "$aside" ]; then
  others=$(printf %s "$others" | sed -e 's/Windows, //' -e 's/, Windows//' -e 's/^Windows$//')
fi

folders="OC BOOT"
is_ours "$to/BOOT" || folders=OC
# Without Windows and Linux, nobody needs the program that Windows has left in BOOT.
[ -z "$aside" ] || [ -n "$others" ] || folders="OC BOOT"
[ -n "$others" ] || [ "$folders" != OC ] || others="another system"
[ -z "$others" ] || say "This drive also starts $others. Those files stay as they are."

ask 'Copy the startup files to it? Type yes and press Return: ' || stop "Stopped."

# What a copy has left that broke off. It takes room, and an old folder may be the only good one. Without the mark,
# somebody else has made these folders.
for folder in $folders; do
  if [ -e "$to/$folder.old" ] || [ -e "$to/$folder.new" ]; then
    [ -f "$to/$MARK" ] || stop "There is a folder $folder.old or $folder.new on this drive already." "Hackbook did not make it, so it stays as it is. Keep using the stick."
    [ -e "$to/$folder" ] || [ ! -e "$to/$folder.old" ] || mv "$to/$folder.old" "$to/$folder" || stop "The old files are in use."
    rm -rf "$to/$folder.new" "$to/$folder.old"
  fi
done

need=$(for folder in $folders; do du -sk "$from/EFI/$folder"; done | awk '{ sum += $1 } END { print sum }')
free=$(df -k "$place" | awk 'END { print $4 }')
[ "$((need + 2048))" -le "$((free))" ] 2>/dev/null || stop "The start area of the drive is too small." "It has $((free / 1024)) MB left, and $((need / 1024 + 2)) MB are needed. Keep using the stick."

say "Copying. This takes a minute."
state="The start area may have some unfinished files. macOS still starts with the stick."
mkdir -p "$to" && say "Hackbook copied the startup files in these folders: $folders" >"$to/$MARK" || stop "The start area can't be written."
for folder in $folders; do
  cp -RX "$from/EFI/$folder" "$to/$folder.new" || stop "The files could not be copied."
done
sync
for folder in $folders; do
  diff -rq -x '._*' -x .DS_Store "$from/EFI/$folder" "$to/$folder.new" >/dev/null || stop "The copy is not like the files on the stick."
done
# Two things are only right for a stick: a menu that waits for ever, because macOS restarts while it installs, and a log
# file at every start. If one of them can't be changed, the file stays as it is on the stick. With a seal (vault),
# OpenCore stops after any change.
calm="$to/OC.new/config.plist"
[ ! -e "$to/OC.new/vault.plist" ] && [ ! -e "$to/OC.new/vault.sig" ] && cp -X "$calm" "$work/calm" && tune "$work/calm" Misc:Boot:Timeout 0 20 && tune "$work/calm" Misc:Debug:Target 67 3 &&
  plutil -lint "$work/calm" >/dev/null 2>&1 && cp -X "$work/calm" "$calm.new" && cmp -s "$work/calm" "$calm.new" && mv "$calm.new" "$calm"
rm -f "$calm.new"
sync
# The files of a Windows that is gone make room, and stay on the drive.
if [ -n "$aside" ]; then
  mkdir -p "$to/$OLD" && mv "$to/Microsoft" "$to/$OLD/Microsoft" || stop "The old files of Windows could not be moved."
  is_ours "$to/BOOT" || [ "$folders" = OC ] || mv "$to/BOOT" "$to/$OLD/BOOT" || stop "The old files of Windows could not be moved."
fi
# The new ones take the place of the old ones. The file that the PC starts first comes last.
for folder in $folders; do
  rm -rf "$to/$folder.old"
  if [ -e "$to/$folder" ]; then
    mv "$to/$folder" "$to/$folder.old" || stop "The old files are in use."
  fi
  if ! mv "$to/$folder.new" "$to/$folder"; then
    [ ! -e "$to/$folder.old" ] || mv "$to/$folder.old" "$to/$folder"
    stop "The files could not be copied."
  fi
done
for folder in $folders; do rm -rf "$to/$folder.old"; done
sync

say "" "Done. Every file was read back and compared."
say ""
if [ -n "$others" ]; then
  say "One more step, because this PC does not know yet that macOS is on this drive too:"
  case $others in
    *,*) say "Start one of them and open Hackbook there. Under After Installing, open Start without the stick," ;;
    *) say "Start $others and open Hackbook there. Under After Installing, open Start without the stick," ;;
  esac
  say "and choose \"No, It Doesn't\". Hackbook then lets the PC try this drive once. Until then, use the stick."
else
  say "Now shut down, take out the stick and turn on the PC."
  wait=$(value "$to/OC/config.plist" Misc:Boot:Timeout)
  case $wait in
    "" | 0 | *[!0-9]*) ;;
    *) [ "$(value "$to/OC/config.plist" Misc:Boot:ShowPicker)" = false ] || say "The menu waits $wait seconds. Then it starts macOS by itself." ;;
  esac
  say "If macOS does not start by itself, choose this drive in the list of drives, as you did with the stick."
  say "If Windows or Linux on another drive always starts first, open Hackbook there. Under After Installing,"
  say "Start without the stick puts macOS first for you."
fi
say "Keep the stick. It starts macOS if something goes wrong."
say "After a change in Hackbook, update the stick and open this file again."
exit 0
}

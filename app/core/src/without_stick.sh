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

say() { printf '%s\n' "$*"; }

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

say ""
say "Hackbook: start macOS without the stick"
say ""

[ "$(uname)" = Darwin ] || stop "This only works in macOS."
from=$(cd "${0%/*}" 2>/dev/null && pwd) || stop "The stick can't be read."
for file in EFI/OC/OpenCore.efi EFI/OC/config.plist EFI/BOOT/BOOTx64.efi; do
  [ -r "$from/$file" ] || stop "The startup files on the stick can't be read." "If macOS asks whether Terminal may open the stick, choose OK. Otherwise make the stick again with Hackbook."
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
    diskutil unmount "$mine" >/dev/null 2>&1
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
[ "$disk" != "$(value "$work/stick" ParentWholeDisk)" ] || stop "macOS and these startup files are on the same drive already."

# Its start area. There has to be exactly one.
diskutil list -plist "$disk" >"$work/list" 2>/dev/null
n=0
area=""
while found=$(value "$work/list" "AllDisksAndPartitions:0:Partitions:$n:DeviceIdentifier") && [ -n "$found" ]; do
  if [ "$(value "$work/list" "AllDisksAndPartitions:0:Partitions:$n:Content")" = EFI ]; then
    [ -z "$area" ] || stop "The drive with macOS has more than one start area."
    area=$found
  fi
  n=$((n + 1))
done
[ -n "$area" ] || stop "The drive with macOS has no start area." "This happens if it was erased with another scheme than GUID Partition Map. Keep using the stick."

info "$disk" disk
name=$(value "$work/disk" MediaName)
say "The drive with macOS: ${name:-$disk}"
printf 'Copy the startup files to it? Type yes and press Return: '
read -r answer
case $answer in
  yes | Yes | YES | y | Y) ;;
  *) stop "Stopped." ;;
esac

info "$area" area
place=$(value "$work/area" MountPoint)
if [ -z "$place" ]; then
  diskutil mount "$area" >/dev/null 2>&1 || stop "macOS can't open the start area of the drive." "Keep using the stick."
  mine=$area
  info "$area" area
  place=$(value "$work/area" MountPoint)
fi
[ -n "$place" ] && [ "$place" != / ] && [ -d "$place" ] || stop "macOS can't open the start area of the drive." "Keep using the stick."

# Only an empty one, Apple's own folder, or what this program has copied before.
to=$place/EFI
if [ ! -f "$to/$MARK" ]; then
  for old in "$to"/* "$to"/.[!.]*; do
    [ -e "$old" ] || continue
    case ${old##*/} in
      APPLE | Apple | ._* | .DS_Store) ;;
      *) stop "Another system starts from this drive: ${old##*/}" "Hackbook does not touch it. Keep using the stick." ;;
    esac
  done
fi

need=$(du -sk "$from/EFI" | awk '{ print $1 }')
free=$(df -k "$place" | awk 'END { print $4 }')
[ "$((need + 2048))" -le "$((free))" ] 2>/dev/null || stop "The start area of the drive is too small." "It has $((free / 1024)) MB left, and $((need / 1024 + 2)) MB are needed. Keep using the stick."

say "Copying. This takes a minute."
state="The start area may have some unfinished files. macOS still starts with the stick."
mkdir -p "$to" && say "Hackbook copied the startup files in OC and BOOT." >"$to/$MARK" || stop "The start area can't be written."
rm -rf "$to/OC.new" "$to/BOOT.new"
for folder in OC BOOT; do
  cp -RX "$from/EFI/$folder" "$to/$folder.new" || stop "The files could not be copied."
done
sync
for folder in OC BOOT; do
  diff -rq -x '._*' -x .DS_Store "$from/EFI/$folder" "$to/$folder.new" >/dev/null || stop "The copy is not like the files on the stick."
done
# The new ones take the place of the old ones. The file that the PC starts first comes last.
for folder in OC BOOT; do
  rm -rf "$to/$folder.old"
  if [ -e "$to/$folder" ]; then
    mv "$to/$folder" "$to/$folder.old" || stop "The old files are in use."
  fi
  if ! mv "$to/$folder.new" "$to/$folder"; then
    [ ! -e "$to/$folder.old" ] || mv "$to/$folder.old" "$to/$folder"
    stop "The files could not be copied."
  fi
done
rm -rf "$to/OC.old" "$to/BOOT.old"
sync

say "" "Done. Every file was read back and compared."
say ""
say "Now shut down, take out the stick and turn on the PC."
say "If macOS does not start by itself, choose this drive in the list of drives, as you did with the stick."
say "Keep the stick. It starts macOS if something goes wrong."
say "After a change in Hackbook, update the stick and open this file again."
exit 0
}

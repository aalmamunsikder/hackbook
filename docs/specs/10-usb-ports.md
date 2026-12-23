# 10. USB ports

Read from `USBToolBox/tool` at commit `0c6823a2` (MIT, version 0.2) and `USBToolBox/kext` at `b9887b8d` (no licence file). Both are read-only references in `USBToolBox/`. Our code is our own: `app/engine/ports`.

## 1. Why

macOS uses at most 15 ports on one USB controller, and a USB 3 socket counts as two. Ports after that do not work. A map says which ports exist, so that the 15 are the right ones.

## 2. How USBToolBox works

1. **Reads** each controller, its ports and what is plugged in. On Windows from its own `usbdump.exe` (closed file) and WMI, on macOS from the IORegistry. It has no Linux version.
2. **Remembers.** It reads again every 5 seconds and merges the result into `usb.json`. A port that ever had a device stays marked.
3. **Companions.** Windows tells which USB 2 and USB 3 port belong to one socket. Choosing one chooses both.
4. **Guesses the plug.** Type-C: 9. Not reachable by the user: 255. USB 2 with USB 3: 3. USB 3 alone: 255. Otherwise 0. The person can change each one.
5. **Chooses.** Ports with a device, or whose companion had one, are selected. The person changes numbers by hand. More than 15 is only shown in red: it still builds.
6. **Finds the controller** by its unique ACPI name, else bus, device and function, else the registry path, else the PCI id.
7. **Writes** `UTBMap.kext`, a bundle without code, and needs `USBToolBox.kext`.

What the driver does (`USBToolBox.cpp`): it attaches to the controller, removes the ports that ACPI names, removes `ports` and `port-count` that a map of Apple brought, and then sets those of our map. **With no map in its entry it only does the first two steps**, which is all that `UTBDefault` is for. It does not lift the limit.

## 3. What Linux tells

Everything is readable by a normal user below `/sys/bus/usb/devices/usbN/N-0:1.0/usbN-portM`:

| File | Meaning |
|---|---|
| `firmware_node/adr` | The number of the port on its controller. The kernel finds this node by that very number (`usb_acpi_get_companion_for_port`), so it is exact. The USB 3 half goes on counting after the other one, or before it |
| `peer` | The other half of the same socket |
| `connect_type` | From the firmware: `hotplug`, `hardwired`, `not used`, `unknown`. It can be wrong: we saw `not used` on a port with a device |
| `location` | The same value means the same place |
| `device` | Something is plugged in |
| `connector` | A Type-C socket |

## 4. Our rules

- **P1.** The check is optional. Without it, macOS gets the general set-up (`UTBDefault`).
- **P2.** Only reading. Nothing is switched, reset or written.
- **P3.** We choose sockets, not ports. Both halves count as tried when one was used.
- **P4.** What was seen wins over what the firmware says.
- **P5.** At most 15 ports on each controller, never more. Order: built-in devices, sockets that were tried, sockets that the firmware names, built-in places without a device, unknown ones, ports that the firmware calls unused.
- **P6.** A port is left out only if there are more than 15, or if the person said that every socket was tried and the firmware also calls the port unused.
- **P7.** If a socket fits only by half, its USB 2 half stays: a keyboard and the installer still work there.
- **P8.** A controller gets a map only if the number of every port is known. We never guess numbers. It then gets an entry without ports, which does the same as `UTBDefault`. USBToolBox leaves such controllers out completely, and then maps of Apple for the chosen Mac model can apply.
- **P9.** A controller on bus 0 is found by its place, which every system numbers the same way. Others by a unique ACPI name, else by a unique PCI id. Bus numbers above 0 can differ between systems.
- **P10.** Controllers in docks and other things that can be unplugged are left out.
- **P11.** Plug types: Type-C with one USB 3 half is 9, with two is 10. Bluetooth chips and cameras that were there from the start and never went away are 255, even if the firmware calls the port a socket.
- **P12.** Names of devices are only shown. They are never saved.
- **P13.** Never `XhciPortLimit`.
- **P14.** The app keeps every port that has room, so it never claims that all sockets were tried. Ports that the firmware calls unused only fill places that nothing else wants.
- **P15.** The result is saved for this PC and used for every later build, but only while the PC still has the same controllers and port numbers. After a new card or a new BIOS setting the check begins again.

In the app, the check is a page of its own between the choice of macOS and the build. Skip is always there. The tab "If it does not start" of the finished files leads to it too.

## 5. Not done

- Windows on a real PC. It is written (`engine/ports/src/windows`) and its rules are tested with made-up answers, but no real controller has ever answered. Not known: whether the port numbers of Windows are always those of macOS, whether hubs open without administrator rights, and what drivers say about companions and Type-C. A controller with gaps in its numbers gets no map.
- Checking from inside macOS.
- **No map from this has ever run in macOS.**

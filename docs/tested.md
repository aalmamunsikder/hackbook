# What was tried and what was not

Hackbook has more than a thousand automatic tests. They run on Linux, Windows and macOS at every change, with made-up PCs, a made-up drive service and a disk in a file. A test can't tell whether macOS starts on your PC, so here is what really happened.

| | On a real PC | In automatic tests |
|---|---|---|
| Check a PC, Linux | Yes | Yes |
| Check a PC, Windows | Yes | Yes |
| Build the files, Linux and Windows | Yes | Yes, with real downloads and OpenCore's checking program |
| Write a USB stick, Linux | Yes | Yes |
| Write a USB stick, Windows | **Not yet** | Yes, on a whole disk in a file |
| Start the macOS installer | One Intel laptop | |
| Install macOS without internet | **Not yet**. With 1.3.0 and older, macOS says that the installer is damaged | The download and the stick, but not the start |
| Start macOS without the stick | **Not yet** | Yes, with a stand-in for macOS |
| Windows or Linux on the same drive, and macOS in the start list of the PC | **Not yet**. Only the search for the startup files, on a laptop with Windows | Yes, with a made-up start list and made-up drives |
| Hackbook inside macOS | **Not yet on a hackintosh**. It opens on GitHub's Macs | Yes, with a stand-in for macOS and its password |
| Update OpenCore, and repair sleep and sound in macOS | **Not yet** | The changes of the files, but not their effect |
| Check the USB ports, Windows | **Not yet** | Yes, with made-up ports |
| The map of the USB ports in macOS | **Not yet** | Yes, in a virtual PC: macOS Sequoia and Tahoe use the sockets of the map and no others, also past 15 ports |
| Repair a main table that stops macOS, as some laptops have it | **Not yet** | Yes, in a virtual PC: macOS Sequoia and Tahoe hang with the mistake, and the installer starts after the repair |
| Our look for the start menu | **Not yet** | Yes, in OpenCore's real menu in a virtual PC, on small, wide and very fine screens |
| AMD PCs | **Not yet** | Yes, made-up ones |
| Workstations, first Core processors, the newest Intel processors and Microsoft Surface | **Not yet** | Yes, made-up ones |
| Every driver that Hackbook calls an experiment | **Not yet** | Only that it gets into the files with the right settings |

If you try one of these, [tell us how it went](https://github.com/aalmamunsikder/hackbook/issues/new/choose). It helps the next person, whether it worked or not. **Never post** your `EFI` folder, `config.plist` or a full log: they hold serial numbers.

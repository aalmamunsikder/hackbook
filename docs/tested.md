# What was tried and what was not

Hackbook has more than a thousand automatic tests. They run on Linux, Windows and macOS at every change, with made-up PCs, a made-up drive service and a disk in a file. A test can't tell whether macOS starts on your PC, so here is what really happened.

| | On a real PC | In automatic tests |
|---|---|---|
| Check a PC, Linux | Yes | Yes |
| Check a PC, Windows | Yes | Yes |
| Build the files, Linux and Windows | Yes | Yes, with real downloads and OpenCore's checking program |
| Write a USB stick, Linux | Yes | Yes |
| Write a USB stick, Windows | On Windows 11 yes, a tester told us. On Windows 10 it stopped with an error for the same tester. 1.5.1 has a repair, and nobody has tried it there yet | Yes, on a whole disk in a file, on two versions of Windows |
| Start the macOS installer | Yes, three laptops | |
| Install macOS, and use it | Yes, two laptops. On an HP EliteBook 9480m (Core i7-4600U, macOS Ventura 13.7.8, Hackbook 1.5.0) picture, sound, Wi-Fi, Bluetooth, USB, sleep and the Apple Account work ([report](https://github.com/aalmamunsikder/hackbook/issues/6)). The other one starts with the stick, and without it only shows a blue screen of Windows | Yes, macOS Sequoia in a virtual PC |
| Install macOS without internet | **Not yet**. With 1.3.0 and older, macOS says that the installer is damaged | Yes, in a virtual PC without any network: from the start menu to the desktop of macOS Sequoia in 50 minutes |
| Start macOS without the stick | Yes, on the HP EliteBook 9480m. Not on the other laptop: the PC still starts an old Windows first | Yes, in a virtual PC: the file on the stick copied the startup files in macOS Sequoia, and macOS then started from its own drive |
| Windows or Linux on the same drive, and macOS in the start list of the PC | **Not yet**. Only the search for the startup files, on a laptop with Windows | Yes, with a made-up start list and made-up drives |
| Hackbook inside macOS | **Not yet**. It opens on GitHub's Macs | Yes, in a virtual PC: Hackbook 1.4.0 got itself with the file on the stick, checked macOS Sequoia, looked for updates and changed the start menu. The rest, and everything new in 1.5.0, only with a stand-in for macOS |
| Update OpenCore, and repair sleep and sound in macOS | **Not yet** | The changes of the files, but not their effect. The repair for a PC that wakes up at once was never switched on in a real macOS |
| Turn hibernation off in macOS, and undo it | **Not yet** | Yes, with a stand-in for macOS. A real macOS Sequoia in a virtual PC took the same settings, and took them back |
| Copy the startup files from the stick to the drive in macOS | **Not yet** | Yes, with a stand-in for macOS |
| Check the USB ports, Windows | **Not yet** | Yes, with made-up ports |
| Choose the USB ports by hand | **Not yet** | Yes, in a virtual PC: macOS Sequoia used exactly the chosen ports, also past port 15. Not known: whether a USB 3 stick works in a socket that only has its slow half on |
| The map of the USB ports in macOS | **Not yet** | Yes, in a virtual PC: macOS Sequoia and Tahoe use the sockets of the map and no others, also past 15 ports |
| Repair a main table that stops macOS, as some laptops have it | **Not yet** | Yes, in a virtual PC: macOS Sequoia and Tahoe hang with the mistake, and the installer starts after the repair. If a second table has the same mistake, it is repaired too: macOS Sequoia started in 17 of 17 trials with repaired tables. Mistakes that Hackbook can't repair stop the build with a message, and some rare ones only give a warning |
| Restart into the BIOS with a button, and look at Secure Boot afterwards | **Not yet**, on neither Windows nor Linux | Yes, with a made-up PC that does not really restart |
| "What did the screen show last?" and the changes that follow | **Not yet** | Yes, with made-up logs and drives. Not whether a change helps |
| Save the reason of a crash on the drive, and read it | **Not yet** | Yes, in a virtual PC with this setting changed by hand: OpenCore saved the report at the next start, and Hackbook read it. A real PC also has to keep the report in its memory until then |
| Our look for the start menu | **Not yet** | Yes, in OpenCore's real menu in a virtual PC, on small, wide and very fine screens |
| Sound over HDMI with Intel graphics | **Not yet** | Only that the settings get into the files |
| Touchpads of ThinkPads, and of laptops with Intel processors of the 11th to 14th generation | **Not yet** | Only that the fitting driver gets into the files |
| Say before the installation that a laptop has no deep sleep | **Not yet** | Yes, with made-up laptops |
| Our own driver for the Radeon RX 6300, 6400, 6500 XT, 6700 and 6750 | **Not yet**. No real card has been reported running | It loads in macOS Sequoia in a virtual PC, and every place that it changes was compared with Apple's drivers of 15.8.5 |
| Linux in the start menu, beside macOS and Windows | **Not yet** | Only that the right entries get into the files |
| Put the old start files of an erased Windows aside | **Not yet** | Yes, with a stand-in for macOS |
| Connect OpenCode | It connects to Hackbook on a real PC. Nobody has repaired a hackintosh with it yet | |
| AMD PCs | **Not yet** | Yes, made-up ones |
| Workstations, the last Core 2 and the first Core processors, the newest Intel processors and Microsoft Surface | **Not yet** | Yes, made-up ones |
| "Tell Others How It Went..." | Yes, a first report has arrived | Yes, the lines, and that made-up private data stays out |
| Every driver that Hackbook calls an experiment | **Not yet** | Only that it gets into the files with the right settings |

If you try one of these, choose **Tell Others How It Went...** in Hackbook, or [fill in the form](https://github.com/aalmamunsikder/hackbook/issues/new?template=real-pc.yml). It helps the next person, whether it worked or not. **Never post** your `EFI` folder, `config.plist` or a full log: they hold serial numbers.

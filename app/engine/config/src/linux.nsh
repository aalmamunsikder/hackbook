@echo -off
# Made by Hackbook. "Linux" in the start menu opens this file. It starts the program that the Linux on this PC
# has put into its own folder, as the PC itself does. The first one that is found counts.
cls
for %f run (0 60)
  if exist fs%f:\EFI then
    for %p in ubuntu\shimx64 ubuntu\grubx64 linuxmint\shimx64 linuxmint\grubx64 fedora\shimx64 fedora\grubx64 debian\shimx64 debian\grubx64 opensuse\shim opensuse\grubx64 systemd\shim manjaro\grubx64 EndeavourOS\grubx64 arch\grubx64 GRUB\grubx64 pop\shimx64 zorin\shimx64 zorin\grubx64 elementary\shimx64 neon\shimx64 tuxedo\shimx64 kali\grubx64 parrot\grubx64 Garuda\grubx64 cachyos\grubx64 void\grubx64 gentoo\grubx64 NixOS-boot\grubx64 steamos\steamcl steamos\grubx64 mageia\grubx64 rocky\shimx64 almalinux\shimx64 centos\shimx64 redhat\shimx64 refind\refind_x64 limine\limine_x64 systemd\systemd-bootx64
      if exist fs%f:\EFI\%p.efi then
        fs%f:
        \EFI\%p.efi
        goto end
      endif
    endfor
  endif
endfor
echo "Hackbook found no Linux on the drives of this PC."
echo "To start it, turn the PC on and choose its drive in the list of the PC."
pause
:end
exit

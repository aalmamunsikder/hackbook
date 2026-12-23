//! Prints what the scan finds in this PC, to the terminal only.
//!
//! `cargo run -p hackbook-detect --example show`, or with a folder that stands for `/`.
//! With `--json` it prints the whole profile.

use std::path::Path;

use hackbook_data::HardwareData;
use hackbook_detect::{detect_linux_with, Detection};
use hackbook_types::{DeviceKey, Fact, HwId, PciId, Tri};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let json = arguments.iter().any(|argument| argument == "--json");
    let root = arguments.iter().find(|argument| !argument.starts_with("--")).map_or("/", String::as_str);

    let empty = HardwareData::default();
    let data = HardwareData::bundled().unwrap_or_else(|error| {
        eprintln!("The tables cannot be used ({error}). Many devices will have no name.\n");
        &empty
    });
    match detect_linux_with(Path::new(root), data) {
        Ok(found) if json => match serde_json::to_string_pretty(&found) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("{error}"),
        },
        Ok(found) => show(&found),
        Err(error) => eprintln!("The scan failed: {error}"),
    }
}

/// A value with how sure we are, or the reason why it is missing.
fn fact<T: std::fmt::Debug>(fact: &Fact<T>) -> String {
    match (fact.value(), fact.confidence()) {
        (Some(value), Some(confidence)) => format!("{value:?} ({confidence:?}, {})", fact.source().0),
        _ => format!("unknown ({:?})", fact.reason().unwrap_or_default()),
    }
}

fn text(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("unknown")
}

fn id(value: Option<HwId>) -> String {
    match value {
        Some(HwId::Pci(id)) => format!("PCI {id}"),
        Some(HwId::Usb(id)) => format!("USB {id}"),
        Some(HwId::Codec(id)) => format!("codec {id}"),
        None => "no id".into(),
    }
}

fn pci(value: Option<PciId>) -> String {
    value.map_or("no id".into(), |id| format!("PCI {id}"))
}

fn key(value: &Option<DeviceKey>) -> &str {
    value.as_ref().map_or("unknown", DeviceKey::as_str)
}

fn show(found: &Detection) {
    let p = &found.profile;
    println!("{}", if p.board.display_name.is_empty() { "PC without a name" } else { &p.board.display_name });
    println!("  form           {}", fact(&p.form_factor));
    println!("  built-in screen {:?}, battery {:?}", p.has_internal_panel, p.has_battery);
    println!("  board          {} / {}", text(&p.board.board_manufacturer), text(&p.board.board_model));
    println!("  chipset        {}", fact(&p.board.chipset));
    println!("  firmware       {} {} of {}", text(&p.firmware.vendor), text(&p.firmware.version), text(&p.firmware.release_date));
    println!("  start mode     {}, {} bit", fact(&p.firmware.boot_mode), fact(&p.firmware.uefi_bitness));
    println!("  Secure Boot    {}", fact(&p.firmware.secure_boot));
    println!("  OpenCore       {:?}, real Mac {:?}, virtual {:?}", p.started_through_opencore, p.collection.real_mac, p.collection.virtual_machine);

    println!("\nProcessor: {}", p.cpu.display_name);
    if let Some(s) = p.cpu.signature {
        println!("  signature      family {}, model {}, stepping {}", s.family, s.model, s.stepping);
    }
    println!("  code name      {}", fact(&p.cpu.codename));
    println!("  segment        {}", fact(&p.cpu.segment));
    let t = &p.cpu.topology;
    println!("  cores          {}, threads {:?}, packages {}", fact(&t.physical_cores), t.logical_processors, fact(&t.packages));
    println!("  features       {:?}", p.cpu.features);

    println!("\nGraphics");
    for gpu in &p.gpus {
        println!("  {} [{}] {}", gpu.name, gpu.id, gpu.key);
        println!("      kind {}, family {}", fact(&gpu.kind), fact(&gpu.family));
        println!("      large memory window {}, first picture {:?}", fact(&gpu.large_bar), gpu.boot_display);
    }
    for m in &p.monitors {
        println!("  screen {} on {} through {}, {}, built in {:?}, active {:?}",
            m.name, key(&m.gpu), fact(&m.connector), fact(&m.native_resolution), m.internal_panel, m.active);
    }

    println!("\nStorage");
    for c in &p.storage {
        println!("  {} [{}] {:?} {}", c.name, pci(c.id), c.mode, c.key);
        println!("      hides NVMe {}, running system {:?}", fact(&c.hides_nvme), c.holds_running_os);
    }
    for d in &p.drives {
        let size = d.decimal_gb().map_or("size unknown".into(), |gb| format!("{gb} GB"));
        println!("  drive {} ({size}, firmware {}) on {}", d.model, text(&d.firmware), key(&d.controller));
        println!("      {} external {:?}, spins {:?}, running system {:?}, in use {:?}, Windows {:?}, behind RAID or VMD {:?}",
            pci(d.pci), d.external, d.rotational, d.holds_running_os, d.in_use, d.holds_windows, d.behind_vmd_or_raid);
    }

    println!("\nNetwork and Bluetooth");
    for n in &p.network {
        println!("  {} [{}] {:?}, connected {:?}, removable {:?}", n.name, id(n.id), n.kind, n.link, n.removable);
    }
    for b in &p.bluetooth {
        println!("  {} [{}] Bluetooth, removable {:?}", b.name, id(b.id), b.removable);
    }

    println!("\nSound");
    for a in &p.audio {
        println!("  {} [{}] {:?} on {:?}, controller {}, {:?}", a.name, id(a.id), a.role, a.bus, key(&a.controller), a.endpoints);
    }

    println!("\nKeyboards, touchpads, readers");
    for i in &p.input {
        println!("  {} [{}] {:?} over {:?}, ACPI {}, built in {:?}, SMBus {:?}",
            i.name, id(i.id), i.kind, i.transport, text(&i.acpi_hid), i.internal, i.smbus_capable);
    }
    for o in &p.other {
        println!("  {} [{}] {:?}", o.name, id(o.id), o.kind);
    }

    println!("\nUSB");
    for c in &p.usb {
        println!("  {} [{}] {:?}, all ports known {:?}", c.name, pci(c.id), c.kind, c.all_ports_known);
        for port in &c.ports {
            let used = if port.in_use == Tri::Yes { "in use" } else { "" };
            println!("      port {:2} {:?} {:?} {used}", port.number, port.speed, port.connector);
        }
    }

    println!("\nPCI functions: {}", p.pci.len());
    for f in &p.pci {
        let path = f.path.as_ref().map_or("no path".into(), ToString::to_string);
        let acpi = f.acpi.as_ref().map_or("-".into(), |a| {
            let below: String = a.below.iter().map(|(d, f)| format!(" > {d:x}.{f:x}")).collect();
            format!("{}{below}", a.path)
        });
        let class = f.class.map_or("-".into(), |class| format!("{:04x}", class.base_and_sub()));
        println!("  {} {class} {} {path} {acpi} {}", f.key, f.id, f.name);
    }
    println!("ACPI devices: {}", p.acpi_devices.len());

    println!("\nQuestions: {:?}", found.questions.iter().map(|q| q.code).collect::<Vec<_>>());
    println!("Issues:");
    for issue in &found.issues {
        println!("  {:?}, blocks {:?} {:?}", issue.code, issue.blocks, issue.message.args);
    }
    let broken = p.broken_keys();
    if !broken.is_empty() {
        println!("Broken links in the profile: {broken:?}");
    }
}

//! Counts the drives of this computer: shown, and hidden with the reason. Only reads, and
//! prints no names. `cargo run --offline -p hackbook-usb --example count_drives`

use hackbook_usb::{drives_of_this_computer, Sticks, UsbError};

fn main() -> Result<(), UsbError> {
    let list = Sticks::open(drives_of_this_computer(&[])?, 0, Default::default())?.list()?;
    println!("shown: {}", list.sticks.len());
    for stick in &list.sticks {
        println!("  {:?}", stick.verdict);
    }
    println!("hidden: {}", list.hidden_count());
    for hidden in &list.hidden {
        println!("  {:?}: {}", hidden.why, hidden.count);
    }
    Ok(())
}

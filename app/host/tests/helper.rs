//! Starts itself again as the app does, with a made-up `pkexec` that asks for no password.
//! So the helper has no rights, and its honest answer is that it needs them.

#[cfg(target_os = "linux")]
fn main() {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use hackbook_host::{is_administrator, run_helper_if_asked, AdminError, AdminTables, HELPER_ARGUMENT};
    use hackbook_prepare::TablesError;

    if run_helper_if_asked() {
        return;
    }
    if is_administrator() {
        println!("skipped: as administrator, this test would read the tables of this computer");
        return;
    }
    let own = std::env::current_exe().unwrap();

    // Anything beside the one argument: no answer, and above all no normal start.
    for more in ["/etc", HELPER_ARGUMENT] {
        let output = Command::new(&own).args([HELPER_ARGUMENT, more]).output().unwrap();
        assert!(output.status.success() && output.stdout.is_empty() && output.stderr.is_empty());
    }

    let folder = std::env::temp_dir().join(format!("hackbook-helper-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let pkexec = folder.join("pkexec");
    std::fs::write(&pkexec, "#!/bin/sh\nshift\nexec \"$@\"\n").unwrap();
    std::fs::set_permissions(&pkexec, std::fs::Permissions::from_mode(0o700)).unwrap();
    let answer = AdminTables::with_programs(&pkexec, &own).ask(&|| false);
    std::fs::remove_file(&pkexec).unwrap();
    std::fs::remove_dir(&folder).unwrap();

    // A container or a very old PC has no such folder.
    let fine = [TablesError::NeedsRights, TablesError::NoFolder].map(AdminError::Tables);
    assert!(fine.contains(&answer.clone().unwrap_err()), "{answer:?}");
    println!("the helper answered through the pipe");
}

#[cfg(not(target_os = "linux"))]
fn main() {}

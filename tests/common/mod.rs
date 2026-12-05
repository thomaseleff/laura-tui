//! Shared by the integration tests.

use std::path::Path;
use std::time::Duration;

/// How long a client, a fake or a screen may take. Every step spawns processes (`laura`, `cmd.exe`
/// in a ConPTY, a fake's `ping` retry), and on a loaded Windows host many tests doing so at once
/// take up to ~9 s; a hang still fails, just later.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// Puts a fake's script at `path` unless the same script is there. Each test process writes its
/// fakes, and rewriting a script that another process runs fails with ETXTBSY on Linux.
#[allow(dead_code)] // only the crates with a fake call it
pub fn write_script(path: &Path, body: &str) {
    if std::fs::read_to_string(path).is_ok_and(|s| s == body) {
        return;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, body).expect("the target dir is writable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .expect("the script was just written");
    }
    // A rename puts a new file in place, so a running copy keeps the old one. Windows can't
    // replace a running script: then another process put the same one there first.
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        assert!(
            std::fs::read_to_string(path).is_ok_and(|s| s == body),
            "{}: {e}",
            path.display()
        );
    }
}

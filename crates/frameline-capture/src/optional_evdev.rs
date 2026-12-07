use std::fs;
use std::path::Path;

use crate::hyprland_ipc;
pub use crate::InputAccessStatus;

const DEV_INPUT_DIR: &str = "/dev/input";

pub(crate) fn has_readable_evdev_in_dir(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        let Some(suffix) = name.strip_prefix("event") else {
            continue;
        };
        if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if fs::File::open(entry.path()).is_ok() {
            return true;
        }
    }

    false
}

/// Checks whether at least one `/dev/input/event*` device node is readable by the current user,
/// cleanly returning `false` without panicking or requesting root privileges.
pub fn evdev_access_available() -> bool {
    has_readable_evdev_in_dir(Path::new(DEV_INPUT_DIR))
}

pub(crate) fn build_input_access_status(
    evdev_readable: bool,
    hyprland_ipc: bool,
) -> InputAccessStatus {
    let note = match (evdev_readable, hyprland_ipc) {
        (true, true) => {
            "Hyprland IPC and readable /dev/input/event* devices available; cursor, window-focus, and optional click/key telemetry supported."
        }
        (false, true) => {
            "Hyprland IPC available for cursor and window-focus telemetry; /dev/input/event* not readable (no root required; auto-zoom uses dwell and window-focus cues)."
        }
        (true, false) => {
            "Readable /dev/input/event* devices available for optional click/key telemetry; Hyprland IPC unavailable (using Wayland portal cursor mode)."
        }
        (false, false) => {
            "Neither Hyprland IPC nor readable /dev/input/event* devices detected; falling back gracefully to Wayland portal cursor capture (no root required)."
        }
    };

    InputAccessStatus {
        evdev_readable,
        hyprland_ipc,
        note: note.to_string(),
    }
}

/// Probes non-root input telemetry availability (`evdev` read access and Hyprland IPC sockets).
pub fn probe_input_access() -> InputAccessStatus {
    build_input_access_status(evdev_access_available(), hyprland_ipc::is_available())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "frameline-evdev-probe-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn detects_readable_event_nodes_in_directory() {
        let dir = unique_temp_dir("dir-check");
        fs::create_dir_all(&dir).unwrap();

        // Non-matching files do not trigger evdev availability.
        fs::write(dir.join("mice"), b"").unwrap();
        fs::write(dir.join("event-mouse"), b"").unwrap();
        fs::write(dir.join("event"), b"").unwrap();
        assert!(!has_readable_evdev_in_dir(&dir));

        // Missing directory returns false cleanly.
        assert!(!has_readable_evdev_in_dir(&dir.join("nonexistent")));

        // An event<digits> node that is readable returns true.
        let event_node = dir.join("event0");
        fs::write(&event_node, b"").unwrap();
        assert!(has_readable_evdev_in_dir(&dir));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn builds_clear_notes_for_all_input_access_combinations() {
        for evdev in [false, true] {
            for hypr in [false, true] {
                let status = build_input_access_status(evdev, hypr);
                assert_eq!(status.evdev_readable, evdev);
                assert_eq!(status.hyprland_ipc, hypr);
                assert!(!status.note.is_empty());
            }
        }
    }

    #[test]
    fn probes_host_input_access_without_panicking() {
        let status = probe_input_access();
        assert_eq!(status.evdev_readable, evdev_access_available());
        assert_eq!(status.hyprland_ipc, hyprland_ipc::is_available());
        assert!(!status.note.is_empty());
    }
}

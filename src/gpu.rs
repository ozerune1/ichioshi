//! The graphics card's driver, as far as playing things goes. NVIDIA's,
//! updated while the computer's on (its new libraries installed, its old
//! kernel module still loaded), works for nothing that uses the card until
//! the computer restarts: its libraries refuse a kernel module of another
//! version, so video decoding (NVDEC) hangs or fails, and Vulkan and
//! OpenGL find no card (Wine and Proton's games can't draw).

use std::path::Path;

/// NVIDIA's driver, updated but not yet running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stale {
    /// The kernel module's version (running).
    pub running: String,
    /// The libraries' (installed).
    pub installed: String,
}

impl Stale {
    /// What happened, and what to do.
    pub fn advice(&self) -> String {
        format!(
            "NVIDIA's driver was updated to {}, but {} is still running: restart the computer",
            self.installed, self.running
        )
    }
}

/// Where distributions put NVIDIA's libraries.
#[cfg(all(target_os = "linux", not(test)))]
const LIB_DIRS: &[&str] = &[
    "/usr/lib",
    "/usr/lib64",
    "/usr/lib/x86_64-linux-gnu",
    "/usr/lib/aarch64-linux-gnu",
];

/// NVIDIA's driver here, if it was updated and the old one's still running.
#[cfg(not(test))]
pub fn nvidia_stale() -> Option<Stale> {
    #[cfg(target_os = "linux")]
    {
        let libs: Vec<&Path> = LIB_DIRS.iter().map(Path::new).collect();
        stale_in(Path::new("/sys/module/nvidia/version"), &libs)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

#[cfg(test)]
thread_local! {
    /// Tests' own driver (none: fine), whatever this computer's is.
    pub static TEST_STALE: std::cell::RefCell<Option<Stale>> =
        const { std::cell::RefCell::new(None) };
}

/// In tests, as a test sets it (TEST_STALE).
#[cfg(test)]
pub fn nvidia_stale() -> Option<Stale> {
    TEST_STALE.with(|s| s.borrow().clone())
}

/// The kernel module's version (in `module`) against the libraries' in
/// `libs` ("libcuda.so.620.85.02"). Only a clear difference counts: no
/// module, no libraries found (a Flatpak's, elsewhere), or one of them
/// the module's version, and it's not stale.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn stale_in(module: &Path, libs: &[&Path]) -> Option<Stale> {
    let running = std::fs::read_to_string(module).ok()?.trim().to_owned();
    if running.is_empty() {
        return None;
    }
    let mut installed: Vec<String> = libs
        .iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|name| {
            ["libnvidia-glcore.so.", "libcuda.so.", "libnvidia-ml.so."]
                .iter()
                .find_map(|lib| name.strip_prefix(lib))
                .map(str::to_owned)
        })
        // (A full version, not "libcuda.so.1".)
        .filter(|v| v.contains('.') && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .collect();
    if installed.is_empty() || installed.contains(&running) {
        return None;
    }
    installed.sort();
    installed.dedup();
    Some(Stale {
        running,
        installed: installed.join(", "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer(module: Option<&str>, libs: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        if let Some(v) = module {
            std::fs::write(dir.path().join("version"), format!("{v}\n")).unwrap();
        }
        std::fs::create_dir(dir.path().join("lib")).unwrap();
        for l in libs {
            std::fs::write(dir.path().join("lib").join(l), "").unwrap();
        }
        dir
    }

    fn stale(module: Option<&str>, libs: &[&str]) -> Option<Stale> {
        let c = computer(module, libs);
        stale_in(&c.path().join("version"), &[&c.path().join("lib")])
    }

    /// Updated while the computer was on: the libraries are the new
    /// driver's, the module the old one's.
    #[test]
    fn an_update_not_yet_running() {
        let libs = [
            "libcuda.so.1",
            "libcuda.so.620.85.02",
            "libnvidia-glcore.so.620.85.02",
            "libnvidia-ml.so.1",
            "libnvidia-ml.so.620.85.02",
            "libGLX_nvidia.so.620.85.02",
        ];
        let s = stale(Some("620.73.04"), &libs).expect("stale");
        assert_eq!(
            s,
            Stale {
                running: "620.73.04".into(),
                installed: "620.85.02".into()
            }
        );
        assert!(s.advice().contains("restart the computer"));
        assert_eq!(stale(Some("620.85.02"), &libs), None, "restarted since");
    }

    /// Nothing to compare (no NVIDIA card, no libraries where they're
    /// looked for, just "libcuda.so.1"): not stale.
    #[test]
    fn nothing_to_compare() {
        assert_eq!(stale(None, &["libcuda.so.620.85.02"]), None);
        assert_eq!(stale(Some("620.73.04"), &[]), None);
        assert_eq!(stale(Some("620.73.04"), &["libcuda.so.1"]), None);
        assert_eq!(stale(Some(""), &["libcuda.so.620.85.02"]), None);
    }
}

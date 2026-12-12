//! "Move to Applications" (macOS). A copy that runs from the opened dmg, or from a folder that
//! macOS runs it from in a read-only place (App Translocation, for a downloaded copy that the
//! Finder did not move), cannot install an update: the updater fails with "Read-only file system
//! (os error 30)". At each start such a copy asks once to move itself to the Applications folder,
//! with "Not now". After the move it starts again from there. The sign-in (a file in Application
//! Support) and the macOS permissions (kept by the bundle id and the signature) stay.

use tauri::AppHandle;

/// Ask (macOS, only when the app is outside the Applications folders), then `go` on: at once when
/// no question is needed, after "Not now", or when the move failed (the app then says why).
pub fn offer_then(app: &AppHandle, go: impl FnOnce() + Send + 'static) {
    #[cfg(target_os = "macos")]
    {
        if let Some(here) = imp::needs_move() {
            imp::ask(app, here, go);
            return;
        }
    }
    let _ = app;
    go();
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_void, CStr, CString};
    use std::os::raw::c_char;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use tauri::AppHandle;
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

    const BUNDLE_ID: &str = "com.whimpr.whimprflow";

    /// Where this copy runs from: the bundle path, and the original path when macOS translocated it.
    pub struct Here {
        bundle: PathBuf,
        original: Option<PathBuf>,
    }

    /// `Some` when this copy is an app bundle outside /Applications and ~/Applications.
    /// PUBLIK_NO_MOVE_PROMPT=1 turns the question off (test machines).
    pub fn needs_move() -> Option<Here> {
        if std::env::var_os("PUBLIK_NO_MOVE_PROMPT").is_some() {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        // .../WhimprFlow.app/Contents/MacOS/<binary>
        let bundle = exe.ancestors().nth(3)?.to_path_buf();
        if bundle.extension().is_none_or(|e| e != "app") {
            return None; // a development build
        }
        let original = translocated_original(&bundle);
        let real = original.as_deref().unwrap_or(&bundle);
        if in_applications(real) && original.is_none() {
            return None;
        }
        eprintln!(
            "[whimpr] this copy runs from {}{}",
            bundle.display(),
            original.as_ref().map(|o| format!(" (moved there by macOS from {})", o.display())).unwrap_or_default()
        );
        Some(Here { bundle, original })
    }

    fn in_applications(p: &Path) -> bool {
        let home_apps = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
        p.parent().is_some_and(|dir| dir == Path::new("/Applications") || home_apps.as_deref() == Some(dir))
    }

    pub fn ask(app: &AppHandle, here: Here, go: impl FnOnce() + Send + 'static) {
        let handle = app.clone();
        app.dialog()
            .message(
                "WhimprFlow is not in your Applications folder. From here it cannot install updates.\n\n\
                 Move WhimprFlow to the Applications folder? It then starts again from there. You stay signed in.",
            )
            .title("Move WhimprFlow to Applications?")
            .kind(MessageDialogKind::Info)
            .buttons(MessageDialogButtons::OkCancelCustom("Move to Applications".into(), "Not now".into()))
            .show(move |move_it| {
                if !move_it {
                    eprintln!("[whimpr] move to Applications: Not now");
                    go();
                    return;
                }
                match move_and_restart(&here) {
                    Ok(()) => handle.exit(0),
                    Err(e) => {
                        eprintln!("[whimpr] move to Applications failed: {e}");
                        handle
                            .dialog()
                            .message(format!(
                                "WhimprFlow could not move itself to the Applications folder.\n\n{e}\n\n\
                                 Drag WhimprFlow to the Applications folder in the Finder, then open it from there."
                            ))
                            .title("WhimprFlow")
                            .kind(MessageDialogKind::Warning)
                            .show(|_| {});
                        go();
                    }
                }
            });
    }

    /// Copy (or move) the bundle into /Applications (else ~/Applications), take off the download
    /// flag (macOS would else run the copy from a read-only place again), start the copy when this
    /// process has ended, and remove the old copy when it is in a folder that can change.
    fn move_and_restart(here: &Here) -> Result<(), String> {
        let name = here.original.as_deref().unwrap_or(&here.bundle).file_name().ok_or("no app name")?.to_owned();
        let system = PathBuf::from("/Applications");
        let dir = if writable(&system) {
            system
        } else {
            let home = PathBuf::from(std::env::var_os("HOME").ok_or("no home folder")?).join("Applications");
            std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
            home
        };
        let dest = dir.join(&name);
        // A downloaded copy in Applications that macOS still runs from a read-only place: take off
        // the download flag only.
        if let Some(orig) = here.original.as_deref().filter(|o| in_applications(o)) {
            let _ = Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(orig).status();
            return restart_from(orig, None);
        }
        if dest.exists() {
            // Replace an older WhimprFlow only, never another app of the same name.
            if bundle_id(&dest).as_deref() != Some(BUNDLE_ID) {
                return Err(format!("{} is another app.", dest.display()));
            }
            std::fs::remove_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        // The real copy (a translocated bundle is a read-only view of the original).
        let from = here.original.as_deref().filter(|o| o.exists()).unwrap_or(&here.bundle);
        let moved = from_writable_place(from) && std::fs::rename(from, &dest).is_ok();
        if !moved {
            let out = Command::new("/usr/bin/ditto").arg(from).arg(&dest).output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                let _ = std::fs::remove_dir_all(&dest);
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        let _ = Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&dest).status();
        eprintln!("[whimpr] {} {} to {}", if moved { "moved" } else { "copied" }, from.display(), dest.display());
        // Remove the old copy when it can go (not from a dmg).
        if !moved && from_writable_place(from) {
            let _ = std::fs::remove_dir_all(from);
        }
        restart_from(&dest, dmg_volume(from))
    }

    /// Start `dest` once this process has ended; then eject the dmg it ran from.
    fn restart_from(dest: &Path, volume: Option<PathBuf>) -> Result<(), String> {
        let script = format!(
            "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; /usr/bin/open \"$1\"; {eject}",
            pid = std::process::id(),
            eject = if volume.is_some() { "sleep 2; /usr/bin/hdiutil detach \"$2\" -quiet" } else { "true" },
        );
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(script).arg("sh").arg(dest);
        if let Some(v) = &volume {
            cmd.arg(v);
        }
        cmd.spawn().map_err(|e| format!("could not start the moved copy: {e}"))?;
        Ok(())
    }

    fn writable(p: &Path) -> bool {
        extern "C" {
            fn access(path: *const c_char, mode: i32) -> i32;
        }
        CString::new(p.as_os_str().as_bytes()).is_ok_and(|c| unsafe { access(c.as_ptr(), 2) } == 0)
    }

    /// The bundle and its folder can change: not a dmg, not a read-only place.
    fn from_writable_place(bundle: &Path) -> bool {
        dmg_volume(bundle).is_none() && writable(bundle) && bundle.parent().is_some_and(writable)
    }

    /// "/Volumes/WhimprFlow" for a bundle on a mounted disk image.
    fn dmg_volume(bundle: &Path) -> Option<PathBuf> {
        let mut parts = bundle.components();
        parts.next()?; // "/"
        let first = parts.next()?;
        if first.as_os_str() != "Volumes" {
            return None;
        }
        let vol = PathBuf::from("/Volumes").join(parts.next()?.as_os_str());
        (!writable(bundle) || !writable(&vol)).then_some(vol)
    }

    fn bundle_id(bundle: &Path) -> Option<String> {
        let out = Command::new("/usr/bin/defaults")
            .arg("read")
            .arg(bundle.join("Contents/Info"))
            .arg("CFBundleIdentifier")
            .output()
            .ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    // App Translocation: the original path of a bundle that macOS runs from a read-only random
    // folder (Security.framework, macOS 10.12+).
    type CFURLRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(a: CFAllocatorRef, buf: *const u8, len: isize, dir: u8) -> CFURLRef;
        fn CFURLGetFileSystemRepresentation(url: CFURLRef, resolve: u8, buf: *mut u8, max: isize) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecTranslocateIsTranslocatedURL(path: CFURLRef, is_translocated: *mut u8, error: *mut *const c_void) -> u8;
        fn SecTranslocateCreateOriginalPathForURL(translocated: CFURLRef, error: *mut *const c_void) -> CFURLRef;
    }

    fn translocated_original(bundle: &Path) -> Option<PathBuf> {
        let bytes = bundle.as_os_str().as_bytes();
        unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, 1);
            if url.is_null() {
                return None;
            }
            let mut is = 0u8;
            let ok = SecTranslocateIsTranslocatedURL(url, &mut is, std::ptr::null_mut()) != 0;
            let mut result = None;
            if ok && is != 0 {
                let orig = SecTranslocateCreateOriginalPathForURL(url, std::ptr::null_mut());
                if !orig.is_null() {
                    let mut buf = vec![0u8; 4096];
                    if CFURLGetFileSystemRepresentation(orig, 1, buf.as_mut_ptr(), buf.len() as isize) != 0 {
                        if let Ok(s) = CStr::from_bytes_until_nul(&buf) {
                            result = Some(PathBuf::from(std::ffi::OsStr::from_bytes(s.to_bytes())));
                        }
                    }
                    CFRelease(orig);
                }
            }
            CFRelease(url);
            result
        }
    }
}

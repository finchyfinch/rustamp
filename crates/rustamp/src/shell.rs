//! Explorer integration: "Play in RustAmp" and "Enqueue in RustAmp" on
//! every file type RustAmp opens, RustAmp in "Open with", and a place in
//! Windows' Default apps.
//!
//! Everything is written under HKEY_CURRENT_USER, so it needs no
//! administrator rights and touches only this user's settings. It is off
//! until switched on under Options. Windows 10 and 11 do not let a program
//! make itself the default for a file type; registering makes RustAmp one of
//! the choices, and the user picks it in Settings if they want to.

/// True where there is an Explorer to integrate with.
pub const SUPPORTED: bool = cfg!(target_os = "windows");

/// The file type RustAmp registers its verbs on.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const PROG_ID: &str = "RustAmp.AudioFile";

/// File types to register: everything the player opens, and playlists.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn extensions() -> Vec<&'static str> {
    let mut all = rustamp_audio::supported_extensions();
    all.extend(["m3u", "m3u8", "pls"]);
    all
}

#[cfg(target_os = "windows")]
mod imp {
    use std::io;
    use std::path::{Path, PathBuf};

    use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};
    use winreg::RegKey;

    use super::{extensions, PROG_ID};

    /// The name RustAmp registers under in `RegisteredApplications`.
    const APP_NAME: &str = "RustAmp";

    /// Where everything is written: the real `Software` key, or a scratch
    /// key under it for tests.
    pub(super) struct Root {
        pub(super) base: String,
    }

    impl Root {
        fn user() -> Root {
            Root {
                base: "Software".into(),
            }
        }

        fn classes(&self) -> String {
            format!("{}\\Classes", self.base)
        }

        fn capabilities(&self) -> String {
            format!("{}\\RustAmp\\Capabilities", self.base)
        }
    }

    fn user_hive() -> RegKey {
        RegKey::predef(HKEY_CURRENT_USER)
    }

    /// Add one context-menu verb under `shell`.
    fn verb(shell: &RegKey, name: &str, label: &str, command: &str, icon: &str) -> io::Result<()> {
        let (key, _) = shell.create_subkey(name)?;
        key.set_value("", &label)?;
        key.set_value("MUIVerb", &label)?;
        key.set_value("Icon", &icon)?;
        key.create_subkey("command")?.0.set_value("", &command)?;
        Ok(())
    }

    pub(super) fn register_in(root: &Root, exe: &Path) -> io::Result<()> {
        let hive = user_hive();
        let exe = exe.display().to_string();
        let play = format!("\"{exe}\" \"%1\"");
        let enqueue = format!("\"{exe}\" --enqueue \"%1\"");
        let icon = format!("\"{exe}\",0");
        let classes = root.classes();

        // The file type RustAmp opens, for when it is the default.
        let (prog, _) = hive.create_subkey(format!("{classes}\\{PROG_ID}"))?;
        prog.set_value("", &"Audio file")?;
        prog.create_subkey("DefaultIcon")?.0.set_value("", &icon)?;
        let (shell, _) = prog.create_subkey("shell")?;
        shell.set_value("", &"open")?;
        verb(&shell, "open", "&Play in RustAmp", &play, &icon)?;
        verb(&shell, "enqueue", "&Enqueue in RustAmp", &enqueue, &icon)?;

        // The executable itself, for "Open with".
        let (app, _) = hive.create_subkey(format!("{classes}\\Applications\\rustamp.exe"))?;
        app.set_value("FriendlyAppName", &"RustAmp")?;
        verb(
            &app.create_subkey("shell")?.0,
            "open",
            "&Play in RustAmp",
            &play,
            &icon,
        )?;
        let (supported, _) = app.create_subkey("SupportedTypes")?;

        // What Settings > Default apps lists.
        let (capabilities, _) = hive.create_subkey(root.capabilities())?;
        capabilities.set_value("ApplicationName", &"RustAmp")?;
        capabilities.set_value("ApplicationDescription", &"A cross-platform Winamp 2")?;
        capabilities.set_value("ApplicationIcon", &icon)?;
        let (associations, _) = capabilities.create_subkey("FileAssociations")?;

        for ext in extensions() {
            let dot = format!(".{ext}");
            associations.set_value(&dot, &PROG_ID)?;
            supported.set_value(&dot, &"")?;
            // Offered in "Open with" for the type.
            hive.create_subkey(format!("{classes}\\{dot}\\OpenWithProgids"))?
                .0
                .set_value(PROG_ID, &"")?;
            // On the type's right-click menu, whatever plays it by default.
            let (menu, _) =
                hive.create_subkey(format!("{classes}\\SystemFileAssociations\\{dot}\\shell"))?;
            verb(&menu, "RustAmp.Play", "Play in RustAmp", &play, &icon)?;
            verb(
                &menu,
                "RustAmp.Enqueue",
                "Enqueue in RustAmp",
                &enqueue,
                &icon,
            )?;
        }

        hive.create_subkey(format!("{}\\RegisteredApplications", root.base))?
            .0
            .set_value(APP_NAME, &root.capabilities())?;
        Ok(())
    }

    pub(super) fn unregister_in(root: &Root) -> io::Result<()> {
        let hive = user_hive();
        let classes = root.classes();
        // Each removal stands alone: a piece already gone is not an error.
        let _ = hive.delete_subkey_all(format!("{classes}\\{PROG_ID}"));
        let _ = hive.delete_subkey_all(format!("{classes}\\Applications\\rustamp.exe"));
        let _ = hive.delete_subkey_all(root.capabilities());
        // Only removed if nothing else lives there.
        let _ = hive.delete_subkey(format!("{}\\RustAmp", root.base));
        if let Ok(apps) =
            hive.open_subkey_with_flags(format!("{}\\RegisteredApplications", root.base), KEY_WRITE)
        {
            let _ = apps.delete_value(APP_NAME);
        }
        for ext in extensions() {
            let dot = format!(".{ext}");
            if let Ok(key) =
                hive.open_subkey_with_flags(format!("{classes}\\{dot}\\OpenWithProgids"), KEY_WRITE)
            {
                let _ = key.delete_value(PROG_ID);
            }
            let menu = format!("{classes}\\SystemFileAssociations\\{dot}\\shell");
            let _ = hive.delete_subkey_all(format!("{menu}\\RustAmp.Play"));
            let _ = hive.delete_subkey_all(format!("{menu}\\RustAmp.Enqueue"));
        }
        Ok(())
    }

    /// The executable the registered "Play" command runs, if registered.
    pub(super) fn registered_exe_in(root: &Root) -> Option<PathBuf> {
        let key = user_hive()
            .open_subkey(format!(
                "{}\\{PROG_ID}\\shell\\open\\command",
                root.classes()
            ))
            .ok()?;
        let command: String = key.get_value("").ok()?;
        // `"C:\...\rustamp.exe" "%1"`: the first quoted part.
        let exe = command.strip_prefix('"')?.split('"').next()?;
        Some(PathBuf::from(exe))
    }

    /// Tell Explorer its file associations changed, so menus update now
    /// rather than after a sign-out.
    fn notify_explorer() {
        use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        unsafe {
            SHChangeNotify(
                SHCNE_ASSOCCHANGED as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }

    pub fn register(exe: &Path) -> io::Result<()> {
        register_in(&Root::user(), exe)?;
        notify_explorer();
        Ok(())
    }

    pub fn unregister() -> io::Result<()> {
        unregister_in(&Root::user())?;
        notify_explorer();
        Ok(())
    }

    pub fn registered_exe() -> Option<PathBuf> {
        registered_exe_in(&Root::user())
    }
}

#[cfg(target_os = "windows")]
pub use imp::{register, registered_exe, unregister};

#[cfg(not(target_os = "windows"))]
pub fn register(_exe: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(not(target_os = "windows"))]
pub fn unregister() -> std::io::Result<()> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn registered_exe() -> Option<std::path::PathBuf> {
    None
}

/// True if RustAmp is on Explorer's menus.
pub fn is_registered() -> bool {
    registered_exe().is_some()
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use std::path::Path;

    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    use super::imp::{register_in, registered_exe_in, unregister_in, Root};
    use super::PROG_ID;

    /// A scratch key under HKCU\Software, removed again whatever happens.
    struct Scratch(Root);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            Scratch(Root {
                base: format!("Software\\RustAmp-test-{}-{name}", std::process::id()),
            })
        }

        fn string(&self, path: &str, name: &str) -> Option<String> {
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(format!("{}\\{path}", self.0.base))
                .ok()?
                .get_value(name)
                .ok()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0.base);
        }
    }

    const EXE: &str = r"C:\Program Files\Audio Player\rustamp.exe";

    #[test]
    fn registering_adds_play_and_enqueue_to_every_file_type() {
        let scratch = Scratch::new("verbs");
        register_in(&scratch.0, Path::new(EXE)).unwrap();
        for ext in [".mp3", ".flac", ".ult", ".mid", ".m3u"] {
            let menu = format!("Classes\\SystemFileAssociations\\{ext}\\shell");
            assert_eq!(
                scratch
                    .string(&format!("{menu}\\RustAmp.Play\\command"), "")
                    .as_deref(),
                Some(r#""C:\Program Files\Audio Player\rustamp.exe" "%1""#),
                "{ext}"
            );
            assert_eq!(
                scratch
                    .string(&format!("{menu}\\RustAmp.Enqueue\\command"), "")
                    .as_deref(),
                Some(r#""C:\Program Files\Audio Player\rustamp.exe" --enqueue "%1""#),
                "{ext}"
            );
            assert_eq!(
                scratch
                    .string(&format!("Classes\\{ext}\\OpenWithProgids"), PROG_ID)
                    .as_deref(),
                Some(""),
                "{ext} should offer RustAmp in Open with"
            );
        }
    }

    #[test]
    fn registering_lists_rustamp_in_default_apps() {
        let scratch = Scratch::new("capabilities");
        register_in(&scratch.0, Path::new(EXE)).unwrap();
        let capabilities = scratch.string("RegisteredApplications", "RustAmp").unwrap();
        assert!(
            capabilities.ends_with("RustAmp\\Capabilities"),
            "{capabilities}"
        );
        assert_eq!(
            scratch
                .string("RustAmp\\Capabilities\\FileAssociations", ".ogg")
                .as_deref(),
            Some(PROG_ID)
        );
        assert_eq!(
            registered_exe_in(&scratch.0).as_deref(),
            Some(Path::new(EXE)),
            "the registered path reads back"
        );
    }

    #[test]
    fn unregistering_takes_it_all_away() {
        let scratch = Scratch::new("remove");
        register_in(&scratch.0, Path::new(EXE)).unwrap();
        unregister_in(&scratch.0).unwrap();
        assert_eq!(registered_exe_in(&scratch.0), None);
        assert_eq!(
            scratch.string(
                "Classes\\SystemFileAssociations\\.mp3\\shell\\RustAmp.Play",
                ""
            ),
            None
        );
        assert_eq!(
            scratch.string("Classes\\.mp3\\OpenWithProgids", PROG_ID),
            None
        );
        assert_eq!(scratch.string("RegisteredApplications", "RustAmp"), None);
        // Doing it twice is harmless.
        unregister_in(&scratch.0).unwrap();
    }

    #[test]
    fn nothing_is_registered_until_asked() {
        let scratch = Scratch::new("fresh");
        assert_eq!(registered_exe_in(&scratch.0), None);
    }
}

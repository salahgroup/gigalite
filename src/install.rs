use crate::lang::tr;
use crate::db::{Error, Res};
use std::path::{Path, PathBuf};

pub const EXTENSIONS: [&str; 6] = ["db", "sqlite", "sqlite3", "db3", "s3db", "sl3"];

#[derive(Clone, Debug)]
pub struct Options {
    pub desktop: bool,
    pub associate: bool,
}

#[derive(Clone, Debug)]
pub struct Places {
    pub dir: PathBuf,
    pub menu: PathBuf,
    pub desktop: PathBuf,
    pub registry: String,
}

pub fn icon_rgba(n: usize) -> Vec<u8> {
    let mut rgba = vec![0u8; n * n * 4];
    let k = 64.0 / n as f32;
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = ((x as f32 + 0.5) * k - 32.0, (y as f32 + 0.5) * k - 0.5);
            let inside = |cy: f32| (fx / 25.0).powi(2) + ((fy - cy) / 8.5).powi(2) <= 1.0;
            let mut c = None;
            for (i, top) in [(2, 41.0), (1, 27.0), (0, 13.0)] {
                if inside(top) {
                    c = Some([150, 200, 255]);
                } else if (fx.abs() <= 25.0 && fy > top && fy < top + 9.0) || inside(top + 9.0) && fy > top {
                    c = Some([[26, 98, 214], [22, 84, 186], [18, 70, 158]][i]);
                }
            }
            if let Some(c) = c {
                rgba[(y * n + x) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }
    rgba
}
pub fn icon_png(n: usize) -> Res<Vec<u8>> {
    let i = image::RgbaImage::from_raw(n as u32, n as u32, icon_rgba(n)).ok_or(tr("Icône illisible"))?;
    let mut out = std::io::Cursor::new(vec![]);
    i.write_to(&mut out, image::ImageFormat::Png).map_err(|e| Error(e.to_string()))?;
    Ok(out.into_inner())
}
pub fn icon_ico() -> Res<Vec<u8>> {
    let imgs = [16usize, 32, 48, 256].map(|n| icon_png(n).map(|p| (n, p)));
    let mut o = vec![0, 0, 1, 0, imgs.len() as u8, 0];
    let mut at = 6 + 16 * imgs.len();
    let mut data = vec![];
    for i in imgs {
        let (n, p) = i?;
        o.extend_from_slice(&[n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        o.extend_from_slice(&(p.len() as u32).to_le_bytes());
        o.extend_from_slice(&(at as u32).to_le_bytes());
        at += p.len();
        data.extend_from_slice(&p);
    }
    o.extend_from_slice(&data);
    Ok(o)
}

fn copy_self(to: &Path) -> Res<()> {
    let me = std::env::current_exe()?;
    if to.exists() {
        if std::fs::canonicalize(&me)? == std::fs::canonicalize(to)? {
            return Ok(());
        }
        let old = to.with_extension("old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(to, &old)?;
        if let Err(e) = std::fs::copy(&me, to) {
            let _ = std::fs::rename(&old, to);
            return Err(e.into());
        }
        let _ = std::fs::remove_file(&old);
        return Ok(());
    }
    std::fs::copy(&me, to)?;
    Ok(())
}

#[cfg(windows)]
mod os {
    use super::*;
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    const UNINSTALL: &str = r"Microsoft\Windows\CurrentVersion\Uninstall\GigaLite";

    fn err(e: windows::core::Error) -> Error {
        Error(e.message())
    }
    fn folder(id: &windows::core::GUID) -> Res<PathBuf> {
        use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
        unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(err)?;
            let s = p.to_string().map_err(|e| Error(e.to_string()));
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
            Ok(PathBuf::from(s?))
        }
    }
    impl Places {
        pub fn system() -> Res<Places> {
            use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs};
            Ok(Places { dir: folder(&FOLDERID_LocalAppData)?.join("Programs").join("GigaLite"), menu: folder(&FOLDERID_Programs)?, desktop: folder(&FOLDERID_Desktop)?, registry: "Software".into() })
        }
        pub fn exe(&self) -> PathBuf {
            self.dir.join("GigaLite.exe")
        }
    }
    fn shortcut(at: &Path, exe: &Path, icon: &Path) -> Res<()> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, IPersistFile};
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
        use windows::core::{HSTRING, Interface};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            l.SetPath(&HSTRING::from(exe)).map_err(err)?;
            l.SetIconLocation(&HSTRING::from(icon), 0).map_err(err)?;
            l.SetDescription(&HSTRING::from("GigaLite")).map_err(err)?;
            l.cast::<IPersistFile>().map_err(err)?.Save(&HSTRING::from(at), true).map_err(err)
        }
    }
    fn notify() {
        use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) }
    }
    fn set(k: &RegKey, path: &str, name: &str, v: &str) -> Res<()> {
        Ok(k.create_subkey(path)?.0.set_value(name, &v)?)
    }
    fn remove(k: &RegKey, path: &str) -> Res<()> {
        match k.delete_subkey_all(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    pub fn install(p: &Places, o: &Options) -> Res<PathBuf> {
        std::fs::create_dir_all(&p.dir)?;
        let exe = p.exe();
        let ico = p.dir.join("GigaLite.ico");
        copy_self(&exe)?;
        std::fs::write(&ico, icon_ico()?)?;
        std::fs::create_dir_all(&p.menu)?;
        shortcut(&p.menu.join("GigaLite.lnk"), &exe, &ico)?;
        if o.desktop {
            shortcut(&p.desktop.join("GigaLite.lnk"), &exe, &ico)?;
        }
        let k = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&p.registry)?.0;
        let q = format!("\"{}\"", exe.display());
        for (n, v) in [("DisplayName", "GigaLite".to_string()), ("DisplayVersion", env!("CARGO_PKG_VERSION").into()), ("Publisher", "GigaLite".into()), ("InstallLocation", p.dir.display().to_string()), ("DisplayIcon", ico.display().to_string()), ("UninstallString", format!("{q} --desinstaller")), ("QuietUninstallString", format!("{q} --desinstaller --silencieux"))] {
            set(&k, UNINSTALL, n, &v)?;
        }
        let u = k.create_subkey(UNINSTALL)?.0;
        for (n, v) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", (std::fs::metadata(&exe)?.len() / 1024) as u32)] {
            u.set_value(n, &v)?;
        }
        associate(p, o.associate)?;
        Ok(exe)
    }
    pub fn associate(p: &Places, on: bool) -> Res<()> {
        let k = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&p.registry)?.0;
        if on {
            let cmd = format!("\"{}\" \"%1\"", p.exe().display());
            let ico = p.dir.join("GigaLite.ico").display().to_string();
            for (id, name) in [("GigaLite.Base", tr("Base de données SQLite")), ("GigaLite.Projet", tr("Projet GigaLite"))] {
                set(&k, &format!(r"Classes\{id}"), "", name)?;
                set(&k, &format!(r"Classes\{id}\DefaultIcon"), "", &ico)?;
                set(&k, &format!(r"Classes\{id}\shell\open\command"), "", &cmd)?;
            }
            set(&k, r"GigaLite\Capabilities", "ApplicationName", "GigaLite")?;
            set(&k, r"GigaLite\Capabilities", "ApplicationDescription", tr("Explorateur de bases SQLite"))?;
            for e in EXTENSIONS {
                set(&k, &format!(r"Classes\.{e}\OpenWithProgids"), "GigaLite.Base", "")?;
                set(&k, r"GigaLite\Capabilities\FileAssociations", &format!(".{e}"), "GigaLite.Base")?;
            }
            set(&k, r"Classes\.glproj", "", "GigaLite.Projet")?;
            set(&k, r"GigaLite\Capabilities\FileAssociations", ".glproj", "GigaLite.Projet")?;
            set(&k, "RegisteredApplications", "GigaLite", &format!(r"{}\GigaLite\Capabilities", p.registry))?;
        } else {
            for id in ["GigaLite.Base", "GigaLite.Projet"] {
                remove(&k, &format!(r"Classes\{id}"))?;
            }
            for e in EXTENSIONS {
                if let Ok(x) = k.open_subkey_with_flags(format!(r"Classes\.{e}\OpenWithProgids"), winreg::enums::KEY_ALL_ACCESS) {
                    let _ = x.delete_value("GigaLite.Base");
                }
            }
            if k.open_subkey(r"Classes\.glproj").and_then(|x| x.get_value::<String, _>("")).is_ok_and(|v| v == "GigaLite.Projet") {
                remove(&k, r"Classes\.glproj")?;
            }
            remove(&k, "GigaLite")?;
            if let Ok(x) = k.open_subkey_with_flags("RegisteredApplications", winreg::enums::KEY_ALL_ACCESS) {
                let _ = x.delete_value("GigaLite");
            }
        }
        if p.registry == "Software" {
            notify();
        }
        Ok(())
    }
    pub fn uninstall(p: &Places) -> Res<()> {
        associate(p, false)?;
        let k = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&p.registry)?.0;
        remove(&k, UNINSTALL)?;
        for f in [p.menu.join("GigaLite.lnk"), p.desktop.join("GigaLite.lnk"), p.dir.join("GigaLite.ico"), p.dir.join("GigaLite.old")] {
            if f.exists() {
                std::fs::remove_file(f)?;
            }
        }
        let exe = p.exe();
        let mine = exe.exists() && std::fs::canonicalize(&exe)? == std::fs::canonicalize(std::env::current_exe()?)?;
        if mine {
            use std::os::windows::process::CommandExt;
            let c = format!("/c \"%SystemRoot%\\System32\\ping.exe\" -n 4 127.0.0.1 >nul & del \"{}\" & rmdir \"{}\"", exe.display(), p.dir.display());
            let shell = std::env::var_os("SystemRoot").map_or_else(|| "cmd.exe".into(), |r| PathBuf::from(r).join("System32").join("cmd.exe"));
            std::process::Command::new(shell).raw_arg(c).current_dir(std::env::temp_dir()).creation_flags(0x0800_0000).spawn()?;
        } else {
            if exe.exists() {
                std::fs::remove_file(exe)?;
            }
            let _ = std::fs::remove_dir(&p.dir);
        }
        Ok(())
    }
    pub fn installed() -> bool {
        Places::system().is_ok_and(|p| p.exe().exists())
    }
    pub fn choose_default() -> Res<()> {
        Ok(open::that_detached("ms-settings:defaultapps?registeredAppUser=GigaLite")?)
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;

    impl Places {
        pub fn system() -> Res<Places> {
            if cfg!(target_os = "macos") {
                return Err(tr("Sur macOS, déplacez GigaLite.app dans le dossier Applications").into());
            }
            let home = PathBuf::from(std::env::var_os("HOME").ok_or(tr("Dossier personnel introuvable"))?);
            Ok(Places { dir: home.join(".local/bin"), menu: home.join(".local/share"), desktop: home.join("Desktop"), registry: String::new() })
        }
        pub fn exe(&self) -> PathBuf {
            self.dir.join("gigalite")
        }
    }
    pub fn install(p: &Places, o: &Options) -> Res<PathBuf> {
        std::fs::create_dir_all(&p.dir)?;
        let exe = p.exe();
        copy_self(&exe)?;
        for (f, b) in linux_files(&exe, o.associate)? {
            let f = p.menu.join(f);
            f.parent().map(std::fs::create_dir_all).transpose()?;
            std::fs::write(f, b)?;
        }
        if o.desktop && p.desktop.is_dir() {
            std::fs::copy(p.menu.join("applications/gigalite.desktop"), p.desktop.join("gigalite.desktop"))?;
        }
        refresh(p);
        Ok(exe)
    }
    fn refresh(p: &Places) {
        let _ = std::process::Command::new("update-mime-database").arg(p.menu.join("mime")).status();
        let _ = std::process::Command::new("update-desktop-database").arg(p.menu.join("applications")).status();
    }
    pub fn uninstall(p: &Places) -> Res<()> {
        let mut v: Vec<PathBuf> = linux_files(&p.exe(), true)?.into_iter().map(|f| p.menu.join(f.0)).collect();
        v.push(p.desktop.join("gigalite.desktop"));
        v.push(p.exe());
        for f in v {
            if f.exists() {
                std::fs::remove_file(f)?;
            }
        }
        refresh(p);
        Ok(())
    }
    pub fn installed() -> bool {
        Places::system().is_ok_and(|p| p.exe().exists())
    }
    pub fn choose_default() -> Res<()> {
        for t in ["application/vnd.sqlite3", "application/x-gigalite-project"] {
            std::process::Command::new("xdg-mime").args(["default", "gigalite.desktop", t]).status()?;
        }
        Ok(())
    }
}
pub use os::{choose_default, install, installed, uninstall};

pub fn linux_files(exe: &Path, associate: bool) -> Res<Vec<(&'static str, Vec<u8>)>> {
    let mime = if associate { "MimeType=application/vnd.sqlite3;application/x-sqlite3;application/x-gigalite-project;\n" } else { "" };
    let cmd = exe.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
    let desk = format!("[Desktop Entry]\nType=Application\nName=GigaLite\nComment=SQLite database browser\nComment[fr]=Explorateur de bases SQLite\nExec=\"{cmd}\" %f\nIcon=gigalite\nTerminal=false\nCategories=Development;Database;\nStartupWMClass=gigalite\n{mime}");
    let globs: String = EXTENSIONS.iter().map(|e| format!("<glob pattern=\"*.{e}\"/>")).collect();
    let mut v = vec![("applications/gigalite.desktop", desk.into_bytes()), ("icons/hicolor/256x256/apps/gigalite.png", icon_png(256)?)];
    if associate {
        v.push(("mime/packages/gigalite.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\"><mime-type type=\"application/vnd.sqlite3\"><comment>SQLite database</comment>{globs}</mime-type><mime-type type=\"application/x-gigalite-project\"><comment>GigaLite project</comment><glob pattern=\"*.glproj\"/></mime-type></mime-info>\n").into_bytes()));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fichiers_linux_et_icone() {
        let v = linux_files(Path::new("/home/a b/.local/bin/gigalite"), true).unwrap();
        assert!(String::from_utf8_lossy(&v[0].1).contains("Exec=\"/home/a b/.local/bin/gigalite\" %f\n"));
        resvg::usvg::roxmltree::Document::parse(std::str::from_utf8(&v[2].1).unwrap()).unwrap();
        let ico = icon_ico().unwrap();
        let at = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
        assert_eq!(&ico[at + 1..at + 4], b"PNG");
    }

    #[cfg(windows)]
    #[test]
    fn installation_puis_retrait() {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;
        let d = tempfile::tempdir().unwrap();
        let root = format!(r"Software\GigaLite-test-{}", std::process::id());
        let p = Places { dir: d.path().join("prog"), menu: d.path().join("menu"), desktop: d.path().to_path_buf(), registry: root.clone() };
        let hk = RegKey::predef(HKEY_CURRENT_USER);
        hk.create_subkey(format!(r"{root}\Classes\.db\OpenWithProgids")).unwrap().0.set_value("Autre", &"").unwrap();
        let exe = install(&p, &Options { desktop: true, associate: true }).unwrap();
        install(&p, &Options { desktop: true, associate: true }).unwrap();
        assert!(exe.exists() && p.menu.join("GigaLite.lnk").exists() && p.desktop.join("GigaLite.lnk").exists());
        assert!(!p.dir.join("GigaLite.old").exists());
        let read = |k: &str, v: &str| hk.open_subkey(format!(r"{root}\{k}")).and_then(|x| x.get_value::<String, _>(v)).ok();
        assert_eq!(read(r"Classes\GigaLite.Base\shell\open\command", ""), Some(format!("\"{}\" \"%1\"", exe.display())));
        assert!(read(r"Classes\.sqlite3\OpenWithProgids", "GigaLite.Base").is_some());
        assert!(read(r"Microsoft\Windows\CurrentVersion\Uninstall\GigaLite", "UninstallString").unwrap().ends_with("--desinstaller"));
        uninstall(&p).unwrap();
        assert!(!p.dir.exists() && !p.menu.join("GigaLite.lnk").exists() && !p.desktop.join("GigaLite.lnk").exists());
        assert!(read(r"Classes\GigaLite.Base\shell\open\command", "").is_none() && read(r"Classes\.glproj", "").is_none());
        assert!(read(r"Classes\.db\OpenWithProgids", "GigaLite.Base").is_none() && read(r"Classes\.db\OpenWithProgids", "Autre").is_some());
        hk.delete_subkey_all(&root).unwrap();
    }
}

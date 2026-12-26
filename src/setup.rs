#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! AimLens-Setup.exe: one file that updates Aim Lens in the folder it is
//! already in. The programs are attached to the end of this one:
//!
//!   AimLensSetup --pack <out.exe> <AimLensSetup.exe> <files...>

use aimlens::install;

fn pack(args: &[String]) -> Result<(), String> {
    let [out, setup, files @ ..] = args else {
        return Err("usage: AimLensSetup --pack <out.exe> <AimLensSetup.exe> <files...>".into());
    };
    let read = |p: &String| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    let mut list = Vec::new();
    for f in files {
        let name = std::path::Path::new(f).file_name().unwrap_or_default().to_string_lossy().to_string();
        list.push((name, read(f)?));
    }
    std::fs::write(out, install::pack(&read(setup)?, &list)).map_err(|e| format!("{out}: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--pack") {
        if let Err(e) = pack(&args[1..]) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(windows)]
    win::run();
    #[cfg(not(windows))]
    eprintln!("The setup runs on Windows. On this system use --pack.");
}

#[cfg(windows)]
mod win {
    use aimlens::{install, store};
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const VERSION: &str = env!("CARGO_PKG_VERSION");
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const OWN_KEY: &str = "Software\\AimLens";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn text(w: &[u16]) -> String {
        String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())])
    }

    fn say(msg: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
        let (m, t) = (wide(msg), wide(&format!("Aim Lens {VERSION} setup")));
        unsafe { MessageBoxW(null_mut(), m.as_ptr(), t.as_ptr(), style | MB_SETFOREGROUND) }
    }

    fn reg_get(key: &str, value: &str) -> Option<String> {
        let (k, v) = (wide(key), wide(value));
        let mut buf = [0u16; 2048];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut size) };
        (r == 0).then(|| text(&buf))
    }

    fn reg_set(key: &str, value: &str, data: &str) {
        let (k, v, d) = (wide(key), wide(value), wide(data));
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), v.as_ptr(), REG_SZ, d.as_ptr() as *const _, (d.len() * 2) as u32) };
    }

    fn known_folder(id: u32) -> Option<PathBuf> {
        let mut buf = [0u16; 260];
        let ok = unsafe { SHGetFolderPathW(null_mut(), id as i32, null_mut(), 0, buf.as_mut_ptr()) } == 0;
        ok.then(|| PathBuf::from(text(&buf)))
    }

    /// The running Aim Lens programs: process id and full path.
    fn running() -> Vec<(u32, PathBuf)> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut e);
            while ok != 0 {
                let name = text(&e.szExeFile);
                if [install::RECORDER, install::WINDOW].iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                    let mut path = PathBuf::from(name);
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, e.th32ProcessID);
                    if !h.is_null() {
                        let mut buf = [0u16; 1024];
                        let mut n = buf.len() as u32;
                        if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0 {
                            path = PathBuf::from(text(&buf));
                        }
                        CloseHandle(h);
                    }
                    out.push((e.th32ProcessID, path));
                }
                ok = Process32NextW(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    /// Asks Aim Lens to close, as its own menus do: a running recording is
    /// saved first. False if it is still there after half a minute.
    fn close_aim_lens() -> bool {
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
            let pids = &*(l as *const Vec<u32>);
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if pids.contains(&pid) {
                let mut class = [0u16; 64];
                GetClassNameW(h, class.as_mut_ptr(), 64);
                if text(&class) == "AimLensMain" {
                    PostMessageW(h, WM_COMMAND, store::cmd::QUIT, 0);
                } else if IsWindowVisible(h) != 0 {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            }
            1
        }
        for i in 0..150 {
            let pids: Vec<u32> = running().iter().map(|r| r.0).collect();
            if pids.is_empty() {
                return true;
            }
            // again now and then: the window may just have been starting
            if i % 25 == 0 {
                unsafe { EnumWindows(Some(each), &pids as *const Vec<u32> as LPARAM) };
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        false
    }

    fn pick_folder() -> Option<PathBuf> {
        let title = wide("Choose the folder for Aim Lens");
        unsafe {
            let mut b: BROWSEINFOW = std::mem::zeroed();
            b.lpszTitle = title.as_ptr();
            b.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
            let id = SHBrowseForFolderW(&b);
            if id.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let ok = SHGetPathFromIDListW(id, buf.as_mut_ptr());
            CoTaskMemFree(id as *const _);
            (ok != 0).then(|| PathBuf::from(text(&buf)))
        }
    }

    fn sessions(n: usize) -> String {
        format!("{n} session{}", if n == 1 { "" } else { "s" })
    }

    fn find() -> Vec<install::Found> {
        let mut exact: Vec<PathBuf> = running().iter().filter_map(|r| r.1.parent().map(Path::to_path_buf)).collect();
        exact.extend(reg_get(OWN_KEY, "Folder").map(PathBuf::from));
        // "C:\...\AimLens.exe" --tray
        exact.extend(reg_get(RUN_KEY, "AimLens").and_then(|c| Path::new(c.split('"').nth(1)?).parent().map(Path::to_path_buf)));
        let mut roots: Vec<PathBuf> = [CSIDL_PERSONAL, CSIDL_DESKTOPDIRECTORY].iter().filter_map(|&c| known_folder(c)).collect();
        roots.extend(known_folder(CSIDL_LOCAL_APPDATA).map(|p| p.join("Programs")));
        roots.extend(std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Downloads")));
        let mut found = install::scan(&roots, 2);
        // next to a copy that is known, or to this file, there may be others
        let own = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let beside: Vec<PathBuf> = exact.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).chain(own).collect();
        for f in install::scan(&exact, 0).into_iter().chain(install::scan(&beside, 1)) {
            if !found.iter().any(|o| same(&o.dir, &f.dir)) {
                found.push(f);
            }
        }
        found
    }

    fn same(a: &Path, b: &Path) -> bool {
        a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
    }

    pub fn run() {
        unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
        match update() {
            Ok(()) => {}
            Err(e) => {
                say(&e, MB_ICONERROR);
            }
        }
    }

    fn update() -> Result<(), String> {
        let exe = std::env::current_exe().and_then(std::fs::read).map_err(|e| format!("The setup can't read its own file: {e}"))?;
        let files = install::unpack(&exe)?;
        let found = find();
        let remembered = reg_get(OWN_KEY, "Folder").map(PathBuf::from);
        let mut target = match install::choose(&found, remembered.as_deref()) {
            Some(i) => found[i].dir.clone(),
            None => known_folder(CSIDL_PERSONAL).ok_or("Windows didn't say where your Documents folder is.")?.join("Aim Lens"),
        };

        loop {
            let here = found.iter().find(|f| same(&f.dir, &target)).cloned().or_else(|| install::look(&target));
            let mut msg = match &here {
                Some(f) => {
                    let v = if f.version.is_empty() { "an older version".into() } else { format!("version {}", f.version) };
                    format!("Update Aim Lens in this folder?\n\n{}\n\nIt has {v} and {}. Your sessions and settings stay.", target.display(), sessions(f.sessions))
                }
                None => format!("Install Aim Lens in this folder?\n\n{}", target.display()),
            };
            if here.as_ref().is_some_and(|f| install::newer(&f.version, VERSION)) {
                msg += &format!("\n\nThat version is NEWER than this setup ({VERSION}). Only go on if you want the older one back.");
            }
            if !running().is_empty() {
                msg += "\n\nAim Lens is open. It will be closed first, and a running recording is saved.";
            }
            msg += "\n\nYes: go on\nNo: choose another folder";
            match say(&msg, MB_YESNOCANCEL | MB_ICONQUESTION) {
                IDYES => break,
                IDNO => {
                    if let Some(p) = pick_folder() {
                        // not between someone's other files
                        let in_use = !p.join(install::RECORDER).exists() && std::fs::read_dir(&p).is_ok_and(|mut d| d.next().is_some());
                        target = if in_use { p.join("Aim Lens") } else { p };
                    }
                }
                _ => return Ok(()),
            }
        }

        let used = |d: &Path| found.iter().find(|f| same(&f.dir, d)).map(|f| f.last_used);
        let others: Vec<&install::Found> = found.iter().filter(|f| !same(&f.dir, &target)).collect();
        let mut with_new: Vec<(&install::Found, usize)> = others.iter().map(|f| (*f, install::missing(&target, &f.dir).len())).filter(|x| x.1 > 0).collect();
        with_new.sort_by_key(|x| x.0.last_used);
        // the settings in use are those of the copy that was used last
        let settings = with_new.last().map(|x| x.0).filter(|f| used(&target).is_none_or(|t| f.last_used > t));
        if !with_new.is_empty() {
            let mut msg = String::from("There are sessions in other Aim Lens folders too:\n");
            for (f, n) in &with_new {
                msg += &format!("\n{}: {}", f.dir.display(), sessions(*n));
            }
            msg += "\n\nCopy them, so everything is in one place? The other folders stay as they are.";
            if let Some(f) = settings {
                msg += &format!("\n\nYou used {} last, so its settings are copied too.", f.dir.file_name().unwrap_or_default().to_string_lossy());
            }
            match say(&msg, MB_YESNOCANCEL | MB_ICONQUESTION) {
                IDYES => {}
                IDNO => with_new.clear(),
                _ => return Ok(()),
            }
        }

        if !close_aim_lens() {
            return Err("Aim Lens is still open. Close its window, choose Quit in its tray menu, and start this setup again. Nothing was changed.".into());
        }
        install::replace_files(&target, &files).map_err(|e| format!("The files in {} couldn't be replaced: {e}\n\nYour old version is still there.", target.display()))?;
        reg_set(OWN_KEY, "Folder", &target.to_string_lossy());
        if reg_get(RUN_KEY, "AimLens").is_some() {
            reg_set(RUN_KEY, "AimLens", &format!("\"{}\" --tray", target.join(install::RECORDER).display()));
        }
        let mut copied = 0;
        let mut trouble = String::new();
        for (f, _) in &with_new {
            match install::bring_over(&target, &f.dir) {
                Ok(n) => copied += n,
                Err(e) => trouble += &format!("\n\nNot everything from {} could be copied: {e}. Start this setup again to copy the rest.", f.dir.display()),
            }
        }
        if let Some(f) = settings.filter(|_| !with_new.is_empty()) {
            if let Err(e) = install::take_settings(&target, &f.dir) {
                trouble += &format!("\n\nThe settings from {} couldn't be copied: {e}", f.dir.display());
            }
        }
        let mut msg = format!("Aim Lens {VERSION} is ready in\n{}", target.display());
        if copied > 0 {
            msg += &format!("\n\n{} copied from your other folders.", sessions(copied));
        }
        say(&(msg + &trouble + "\n\nIt opens when you press OK."), if trouble.is_empty() { MB_ICONINFORMATION } else { MB_ICONWARNING });
        std::process::Command::new(target.join(install::WINDOW)).current_dir(&target).spawn().map_err(|e| format!("Aim Lens didn't open: {e}"))?;
        Ok(())
    }
}

//! The games Aim Lens knows: how each one turns mouse counts into degrees,
//! and how to recognise its window. The window is recognised by its title,
//! class name and program name, which any program can read; Aim Lens never
//! opens the game's process.

/// One built-in game.
pub struct BuiltIn {
    pub id: &'static str,
    pub name: &'static str,
    /// Text the game's window title contains (any of them, case ignored).
    pub titles: &'static [&'static str],
    /// The game's program file. An entry that starts with "-" matches the end.
    pub exes: &'static [&'static str],
    /// Other names a window title can start with (some versions of Call of
    /// Duty name the window after the game mode or the part of the series).
    pub starts: &'static [&'static str],
    /// Degrees the view turns per mouse count at sensitivity 1.
    pub yaw: f64,
    pub sens_label: &'static str,
    pub sens_min: f64,
    pub sens_max: f64,
    pub sens_default: f64,
    /// Does holding the right button aim down sights by default?
    pub right_ads: bool,
    pub ads_label: &'static str,
    pub fov_default: f64,
    /// typical fire rate of an automatic rifle in the game (rounds per minute)
    pub rpm_default: f64,
    pub note: &'static str,
}

/// Yaw values: Call of Duty and Overwatch 2 0.0066, Valorant 0.07, CS2 and
/// Apex 0.022, Marvel Rivals 0.0175, Fortnite 0.005555 per % of X-axis
/// sensitivity. These are the values the common sensitivity converters use.
pub const BUILT_IN: &[BuiltIn] = &[
    BuiltIn {
        id: "cod",
        name: "Call of Duty",
        titles: &["Call of Duty"],
        // cod.exe, and cod22-cod.exe, cod24-cod.exe… for the yearly games
        exes: &["cod.exe", "-cod.exe", "ModernWarfare.exe", "BlackOpsColdWar.exe"],
        starts: &["Warzone", "Modern Warfare", "Black Ops"],
        yaw: 0.0066,
        sens_label: "Mouse sensitivity",
        sens_min: 0.5,
        sens_max: 20.0,
        sens_default: 6.0,
        right_ads: true,
        ads_label: "ADS sensitivity multiplier",
        fov_default: 100.0,
        rpm_default: 750.0,
        note: "Black Ops 7, Black Ops 6, Warzone and Modern Warfare all use the same scale.",
    },
    BuiltIn {
        id: "valorant",
        name: "Valorant",
        titles: &["VALORANT"],
        exes: &["VALORANT-Win64-Shipping.exe"],
        starts: &[],
        yaw: 0.07,
        sens_label: "Sensitivity",
        sens_min: 0.05,
        sens_max: 5.0,
        sens_default: 0.4,
        right_ads: true,
        ads_label: "Scoped sensitivity multiplier",
        fov_default: 103.0,
        rpm_default: 585.0,
        note: "Right button is aim down sights or scope for most guns.",
    },
    BuiltIn {
        id: "cs2",
        name: "Counter-Strike 2",
        titles: &["Counter-Strike 2"],
        exes: &["cs2.exe"],
        starts: &[],
        yaw: 0.022,
        sens_label: "Sensitivity",
        sens_min: 0.1,
        sens_max: 10.0,
        sens_default: 1.25,
        right_ads: false,
        ads_label: "Zoom sensitivity ratio",
        fov_default: 106.0,
        rpm_default: 600.0,
        note: "Right button is a scope only on some guns, so it isn't treated as aiming down sights.",
    },
    BuiltIn {
        id: "apex",
        name: "Apex Legends",
        titles: &["Apex Legends"],
        exes: &["r5apex.exe", "r5apex_dx12.exe"],
        starts: &[],
        yaw: 0.022,
        sens_label: "Mouse sensitivity",
        sens_min: 0.1,
        sens_max: 10.0,
        sens_default: 2.0,
        right_ads: true,
        ads_label: "ADS multiplier (1x scope)",
        fov_default: 106.0,
        rpm_default: 600.0,
        note: "",
    },
    BuiltIn {
        id: "overwatch",
        name: "Overwatch 2",
        titles: &["Overwatch"],
        exes: &["Overwatch.exe"],
        starts: &[],
        yaw: 0.0066,
        sens_label: "Sensitivity",
        sens_min: 1.0,
        sens_max: 100.0,
        sens_default: 15.0,
        right_ads: false,
        ads_label: "Relative aim sensitivity while zoomed (as a fraction)",
        fov_default: 103.0,
        rpm_default: 0.0,
        note: "Right button is a hero ability for most heroes.",
    },
    BuiltIn {
        id: "fortnite",
        name: "Fortnite",
        titles: &["Fortnite"],
        exes: &["FortniteClient-Win64-Shipping.exe"],
        starts: &[],
        yaw: 0.005555,
        sens_label: "X-axis sensitivity (%)",
        sens_min: 0.5,
        sens_max: 50.0,
        sens_default: 6.5,
        right_ads: true,
        ads_label: "Targeting sensitivity (as a fraction: 45% = 0.45)",
        fov_default: 103.0,
        rpm_default: 330.0,
        note: "Type the X-axis value as a percentage: 6.5 for 6.5%.",
    },
    BuiltIn {
        id: "marvel",
        name: "Marvel Rivals",
        titles: &["Marvel Rivals", "Marvel-Win64"],
        exes: &["Marvel-Win64-Shipping.exe"],
        starts: &[],
        yaw: 0.0175,
        sens_label: "Mouse sensitivity",
        sens_min: 0.1,
        sens_max: 20.0,
        sens_default: 2.0,
        right_ads: false,
        ads_label: "Zoom multiplier",
        fov_default: 103.0,
        rpm_default: 0.0,
        note: "Right button is a hero ability for most heroes.",
    },
];

/// How much slower Call of Duty turns while aiming down sights at multiplier 1,
/// with its default settings: ADS Sensitivity Type "Relative" and Monitor
/// Distance Coefficient 1.33. The coefficient picks a point on the screen, in
/// half screen heights from the middle, that takes the same hand movement to
/// reach zoomed in or not. `fov` is horizontal, for a 16:9 screen.
pub fn cod_ads_factor(fov: f64, zoom: f64) -> f64 {
    let t = 1.33 * (fov.clamp(40.0, 150.0).to_radians() / 2.0).tan() * 9.0 / 16.0;
    (t / zoom).atan() / t.atan()
}

pub fn builtin(id: &str) -> Option<&'static BuiltIn> {
    BUILT_IN.iter().find(|g| g.id == id)
}

/// Window classes that are never a game, even when the title names one:
/// web browsers and apps built on them (Discord, Battle.net, Spotify),
/// Firefox and File Explorer. A Steam store page or a YouTube video about
/// Call of Duty must not start a recording.
const NOT_GAME_CLASSES: &[&str] = &["Chrome_WidgetWin_0", "Chrome_WidgetWin_1", "MozillaWindowClass", "CabinetWClass", "ExploreWClass", "OperaWindowClass",
    // text editors, Office and command windows: a note about a game isn't the game
    "Notepad", "Notepad++", "OpusApp", "XLMAIN", "PPTFrameClass", "ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"];

/// Window title endings of browsers and video or chat apps.
const NOT_GAME_TITLE_ENDS: &[&str] = &["google chrome", "mozilla firefox", "microsoft edge", "brave", "opera", "vivaldi", "youtube", "twitch", "discord", "reddit",
    "notepad", "notepad++", "visual studio code", "word", "excel", "powerpoint", "vlc media player"];

/// Is this foreground window something that is never a game?
pub fn never_a_game(title: &str, class: &str) -> bool {
    if title.starts_with("Aim Lens") {
        return true;
    }
    if NOT_GAME_CLASSES.iter().any(|c| class.eq_ignore_ascii_case(c)) {
        return true;
    }
    // only as the app's own name at the end ("… - Brave"), so a game whose
    // title merely ends in such a word still counts
    let t = title.trim().to_lowercase();
    NOT_GAME_TITLE_ENDS.iter().any(|e| t == *e || [" - ", " — ", " – ", " | "].iter().any(|sep| t.ends_with(&format!("{sep}{e}"))))
}

/// Characters that take no space on screen. Call of Duty puts one between all
/// the letters of its window title and class name, and dozens at the end.
fn invisible(ch: char) -> bool {
    matches!(ch, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// A window title or class name as you see it, without invisible characters.
pub fn clean(s: &str) -> String {
    s.chars().filter(|&c| !invisible(c)).collect::<String>().trim().to_string()
}

/// Lower case, without ® ™ ©, and with every kind of space (a no-break
/// space too) as one plain space, so "Call of Duty®" matches "call of duty".
pub fn normalise(s: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for ch in s.chars() {
        if matches!(ch, '®' | '™' | '©') || invisible(ch) {
            continue;
        }
        // a comma counts as a space: it separates the texts in a game's list
        if ch.is_whitespace() || ch == ',' {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.extend(ch.to_lowercase());
    }
    out
}

/// Does a window title match a comma-separated list of title texts?
pub fn title_matches(title: &str, list: &str) -> bool {
    let t = normalise(title);
    list.split(',').map(normalise).any(|s| !s.is_empty() && t.contains(&s))
}

/// Does a window title start with one of these names, as a whole word? A title
/// such as "Black Ops notes.txt - Notepad" names a file and a program, so a
/// " - " after the name doesn't count.
pub fn title_starts(title: &str, names: &[&str]) -> bool {
    let t = normalise(title);
    names.iter().any(|n| {
        t.strip_prefix(&normalise(n)).map(|rest| !rest.starts_with(char::is_alphabetic) && !rest.contains(" - ") && !rest.contains(" – ")).unwrap_or(false)
    })
}

/// Is this program file one of these?
pub fn exe_matches(exe: &str, names: &[&str]) -> bool {
    let e = exe.trim().to_lowercase();
    !e.is_empty() && names.iter().any(|n| if n.starts_with('-') { e.ends_with(&n.to_lowercase()) } else { e == n.to_lowercase() })
}

/// Programs that run many different apps, so their name says nothing.
pub fn shared_exe(exe: &str) -> bool {
    exe.trim().is_empty() || exe_matches(exe, &["javaw.exe", "java.exe", "ApplicationFrameHost.exe", "explorer.exe", "python.exe", "pythonw.exe", "steam.exe", "Battle.net.exe", "wine64-preloader"])
}

/// Parts of Windows itself that come to the front between programs: desktop,
/// taskbar, Start and the Alt+Tab switcher.
const WINDOWS_SHELL_CLASSES: &[&str] = &["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "MultitaskingViewFrame", "XamlExplorerHostIslandWindow", "ForegroundStaging", "TaskSwitcherWnd", "Windows.UI.Core.CoreWindow"];

pub fn windows_shell(class: &str) -> bool {
    WINDOWS_SHELL_CLASSES.iter().any(|c| class.eq_ignore_ascii_case(c))
}

/// A sensitivity as text, with up to 3 decimals: "6", "3.1", "0.365".
pub fn sens_text(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// cm of mouse travel for a full 360° turn.
pub fn cm_per_360(dpi: f64, sens: f64, yaw: f64) -> f64 {
    360.0 / (sens * yaw * dpi.max(1.0)).max(1e-9) * 2.54
}

/// The yaw that gives a measured cm/360 at a sensitivity and DPI.
pub fn yaw_from_cm(cm: f64, dpi: f64, sens: f64) -> f64 {
    360.0 * 2.54 / (cm.max(0.1) * sens.max(1e-6) * dpi.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoomed_in_call_of_duty_turns_slower() {
        assert!((cod_ads_factor(111.0, 1.0) - 1.0).abs() < 1e-12);
        // 80 degrees and a 1.35x zoom: 1.33 half screen heights are 32.1 degrees, 24.9 zoomed in
        assert!((cod_ads_factor(80.0, 1.35) - 0.776).abs() < 0.01, "{}", cod_ads_factor(80.0, 1.35));
        assert!(cod_ads_factor(111.0, 4.0) < cod_ads_factor(111.0, 1.35));
    }
    #[test]
    fn matching() {
        assert!(title_matches("Call of Duty® HQ", "Call of Duty"));
        assert!(title_matches("Call\u{a0}of\u{a0}Duty®: Black Ops 7", "Call of Duty"));
        assert!(title_matches("CALL OF DUTY", "call  of duty"));
        assert!(title_matches("VALORANT  ", "valorant"));
        assert!(title_matches("Marvel Rivals", "Marvel Rivals, Marvel-Win64"));
        assert!(!title_matches("Notepad", " , "));
        assert!(title_matches("Call\u{200b} of\u{2060} Duty®  HQ", "Call of Duty"));
        let cod = builtin("cod").unwrap();
        assert!(title_starts("Warzone™", cod.starts));
        assert!(!title_starts("notes about warzone - Notepad", cod.starts));
        assert!(title_starts("Black Ops 7", cod.starts));
        assert!(!title_starts("Black Ops notes.txt - Editor", cod.starts));
        assert!(!title_starts("Warzones of the world", cod.starts));
        assert!(never_a_game("Call of Duty notes.txt - Notepad", "Notepad"));
        assert!(never_a_game("Call of Duty notes.txt – Notizen", "Notepad"));
        assert_eq!((sens_text(6.0), sens_text(0.365), sens_text(100.0)), ("6".into(), "0.365".into(), "100".into()));
        // the real title and class, as seen on a PC in December 2026
        let real = "C\u{200b}a\u{200b}l\u{200b}l\u{200b} \u{200b}o\u{200b}f\u{200b} \u{200b}D\u{200b}u\u{200b}t\u{200b}y\u{200b}®\u{200b}\u{200b}\u{200b}";
        assert!(title_matches(real, "Call of Duty"));
        assert_eq!(clean(real), "Call of Duty®");
        assert_eq!(clean("\u{200b}C\u{200b}O\u{200b}D\u{200b}\u{200b}"), "COD");
        for exe in ["cod.exe", "COD.exe", "cod24-cod.exe"] {
            assert!(exe_matches(exe, cod.exes), "{exe}");
        }
        for exe in ["", "code.exe", "codex.exe", "cod.exe.txt"] {
            assert!(!exe_matches(exe, cod.exes), "{exe}");
        }
        assert!(windows_shell("XamlExplorerHostIslandWindow"));
        assert!(never_a_game("Call of Duty: Black Ops 7 - Steam - Google Chrome", "Chrome_WidgetWin_1"));
        assert!(never_a_game("Call of Duty - YouTube", "SomethingElse"));
        assert!(!never_a_game("Call of Duty® HQ", "SomeGameClass"));
        assert!(never_a_game("Aim Lens", ""));
        assert!(never_a_game("Some page — Brave", "X"));
        assert!(!never_a_game("Shadow Opera", "UnrealWindow"));
        assert!(!never_a_game("Be Brave", "UnityWndClass"));
        // CoD at 1600 DPI and 3.10: 27.9 cm; Valorant 800 DPI 0.4: 40.8 cm
        assert!((cm_per_360(1600.0, 3.1, 0.0066) - 27.93).abs() < 0.05);
        assert!((cm_per_360(800.0, 0.4, 0.07) - 40.82).abs() < 0.05);
        let y = yaw_from_cm(30.0, 800.0, 1.0);
        assert!((cm_per_360(800.0, 1.0, y) - 30.0).abs() < 1e-9);
    }
}

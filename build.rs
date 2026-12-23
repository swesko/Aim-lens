// Embeds the icon, version info and manifest on Windows builds.
// With the GNU toolchain it uses windres; with MSVC it uses rc.exe if found.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/aimlens.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if env == "gnu" {
        let obj = out.join("app_res.o");
        let pref = if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86") { "i686-w64-mingw32-windres" } else { "x86_64-w64-mingw32-windres" };
        for tool in [pref, "windres"] {
            let ok = Command::new(tool)
                .args(["-I", "res", "-i", "res/app.rc", "-O", "coff", "-o"])
                .arg(&obj)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                println!("cargo:rustc-link-arg-bins={}", obj.display());
                return;
            }
        }
        println!("cargo:warning=windres not found: building without icon and manifest");
    } else {
        let res = out.join("app.res");
        let ok = Command::new("rc.exe").args(["/nologo", "/fo"]).arg(&res).arg("res/app.rc").status().map(|s| s.success()).unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        } else {
            println!("cargo:warning=rc.exe not found: building without icon and manifest (run from a Developer Command Prompt to include them)");
        }
    }
}

use std::{env, path::PathBuf, process::Command};

fn main() {
    for file in ["assets/flydiff.ico", "assets/flydiff.rc"] {
        println!("cargo:rerun-if-changed={file}");
    }
    if !env::var("TARGET")
        .unwrap_or_default()
        .contains("windows-msvc")
    {
        return;
    }
    let compiler = if Command::new("rc.exe").arg("/?").output().is_ok() {
        PathBuf::from("rc.exe")
    } else {
        let kits = env::var_os("WindowsSdkDir")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("ProgramFiles(x86)").expect("Windows SDK location"))
                    .join("Windows Kits/10")
            });
        let mut versions: Vec<_> = std::fs::read_dir(kits.join("bin"))
            .expect("Windows SDK bin directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        versions.sort();
        versions
            .into_iter()
            .rev()
            .map(|p| p.join("x64/rc.exe"))
            .find(|p| p.is_file())
            .expect("Windows SDK resource compiler rc.exe; install the Windows MSVC build tools")
    };
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("flydiff.res");
    let status = Command::new(compiler)
        .args(["/nologo", "/fo"])
        .arg(&output)
        .arg("assets/flydiff.rc")
        .status()
        .expect("run Windows resource compiler");
    assert!(
        status.success(),
        "FlyDiff icon/version resource compilation failed"
    );
    println!("cargo:rustc-link-arg-bin=flydiff={}", output.display());
}

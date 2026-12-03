use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-env-changed=GPUI_FXC_PATH");
    println!("cargo:rerun-if-env-changed=RC");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_path = manifest_dir.join("assets").join("app-icon.ico");
    if !icon_path.is_file() {
        println!(
            "cargo:warning=Missing Windows application icon: {}",
            icon_path.display()
        );
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping EXE icon embedding");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("musicdesk-icon.rc");
    let res_file = out_dir.join("musicdesk-icon.res");
    let escaped = icon_path.to_string_lossy().replace('\\', "\\\\");
    if let Err(err) = fs::write(&rc_file, format!("1 ICON \"{escaped}\"\r\n")) {
        println!("cargo:warning=Failed to write RC script: {err}");
        return;
    }

    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();
    match status {
        Ok(status) if status.success() && res_file.is_file() => {
            println!("cargo:rustc-link-arg-bin=musicdesk={}", res_file.display());
        }
        Ok(status) => {
            println!("cargo:warning=rc.exe exited with {status}; skipping EXE icon embedding");
        }
        Err(err) => {
            println!("cargo:warning=Failed to invoke rc.exe: {err}");
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(rc) = env::var("RC") {
        let path = PathBuf::from(rc);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(fxc) = env::var("GPUI_FXC_PATH") {
        let candidate = Path::new(&fxc).with_file_name("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Ok(status) = Command::new("rc.exe").arg("/?").output()
        && (status.status.success() || !status.stdout.is_empty() || !status.stderr.is_empty())
    {
        return Some(PathBuf::from("rc.exe"));
    }
    for root_var in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Ok(root) = env::var(root_var) else {
            continue;
        };
        let bin_dir = PathBuf::from(root)
            .join("Windows Kits")
            .join("10")
            .join("bin");
        let Ok(entries) = fs::read_dir(&bin_dir) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for dir in versions.into_iter().rev() {
            let candidate = dir.join("x64").join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

//! Ensure `-lasound` (required by macroquad's `audio` feature via quad-alsa-sys)
//! resolves even on systems that ship only the versioned ALSA runtime library
//! (`libasound.so.2`) without the `-devel` `libasound.so` symlink.

use std::path::{Path, PathBuf};

fn find_versioned_alsa() -> Option<PathBuf> {
    if let Ok(out) = std::process::Command::new("ldconfig").arg("-p").output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if line.contains("libasound.so.2 ") {
                    if let Some(path) = line.split_whitespace().last() {
                        let p = PathBuf::from(path);
                        if p.exists() {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }
    [
        "/usr/lib64/libasound.so.2",
        "/usr/lib/libasound.so.2",
        "/usr/lib/x86_64-linux-gnu/libasound.so.2",
        "/lib64/libasound.so.2",
        "/lib/libasound.so.2",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.exists())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let dev_paths = [
        "/usr/lib64",
        "/usr/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/lib64",
        "/lib",
    ];
    if dev_paths.iter().any(|d| Path::new(d).join("libasound.so").exists()) {
        return;
    }

    if let Some(alsa) = find_versioned_alsa() {
        let link_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("alsa-link");
        std::fs::create_dir_all(&link_dir).expect("create alsa-link dir");
        let symlink = link_dir.join("libasound.so");
        if !symlink.exists() {
            std::os::unix::fs::symlink(&alsa, &symlink).expect("create libasound.so symlink");
        }
        println!("cargo:rustc-link-search=native={}", link_dir.display());
        println!("cargo:warning=using ALSA runtime library {} via symlink", alsa.display());
    }
}

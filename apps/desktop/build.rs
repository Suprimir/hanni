// Keep libmtp out of the desktop process. A missing runtime library must
// never prevent opening a local library.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/kindle.c");
    println!("cargo:rerun-if-env-changed=CC");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    publisher();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("hanni-mtp");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "libmtp", "glib-2.0"])
        .output();
    if env::var("TARGET") != env::var("HOST") || !matches!(&flags,Ok(f) if f.status.success()) {
        println!(
            "cargo:warning=Kindle helper unavailable: native Linux, pkg-config, libmtp and GLib headers required"
        );
        return;
    }
    let status = Command::new(env::var_os("CC").unwrap_or_else(|| "cc".into()))
        .args(["-std=gnu11", "-O2", "-Wall", "-Wextra", "-o"])
        .arg(&out)
        .arg("src/kindle.c")
        .args(
            String::from_utf8(flags.unwrap().stdout)
                .unwrap()
                .split_whitespace(),
        )
        .status()
        .expect("compile Kindle helper");
    assert!(status.success(), "failed to build Kindle helper");
    println!("cargo:rustc-env=HANNI_MTP_BUILD={}", out.display());
}

fn publisher() {
    println!("cargo:rerun-if-changed=src/publisher.cpp");
    println!("cargo:rerun-if-env-changed=CXX");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "Qt6WebEngineWidgets"])
        .output();
    if env::var("TARGET") != env::var("HOST") || !matches!(&flags,Ok(f) if f.status.success()) {
        println!(
            "cargo:warning=Publisher layout unavailable: Qt 6 WebEngine Widgets development files required"
        );
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("hanni-publisher");
    let status = Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
        .args([
            "-std=c++20",
            "-O2",
            "-fPIC",
            "-Wall",
            "-Wextra",
            "src/publisher.cpp",
            "-o",
        ])
        .arg(&out)
        .args(
            String::from_utf8(flags.unwrap().stdout)
                .unwrap()
                .split_whitespace(),
        )
        .status()
        .expect("compile publisher helper");
    assert!(status.success(), "failed to build publisher helper");
    println!("cargo:rustc-env=HANNI_PUBLISHER_BUILD={}", out.display());
}

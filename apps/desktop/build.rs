// Keep libmtp out of the desktop process. A missing runtime library must
// never prevent opening a local library.
use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=hanni.rc");
        println!("cargo:rerun-if-changed=assets/hanni.ico");
        embed_resource::compile_for("hanni.rc", ["hanni-desktop"], embed_resource::NONE)
            .manifest_required()
            .expect("compile Hanni's Windows icon");
    }
    println!("cargo:rerun-if-changed=src/kindle.c");
    println!("cargo:rerun-if-changed=src/kindle_kio.c");
    println!("cargo:rerun-if-changed=src/kindle_kio.h");
    println!("cargo:rerun-if-changed=src/helper_io.h");
    println!("cargo:rerun-if-env-changed=CC");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    println!("cargo:rerun-if-env-changed=CXX");
    print_helper();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("hanni-mtp");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "libmtp", "gio-unix-2.0"])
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
        .args(["src/kindle.c", "src/kindle_kio.c"])
        .args(
            String::from_utf8(flags.unwrap().stdout)
                .unwrap()
                .split_whitespace(),
        )
        .status()
        .expect("compile Kindle helper");
    assert!(status.success(), "failed to build Kindle helper");
    // GVfs must load modules from the host, outside the bundled MTP runtime.
    println!("cargo:rerun-if-changed=src/kindle_gvfs.c");
    let gvfs = out.with_file_name("hanni-gvfs");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "gio-2.0"])
        .output()
        .expect("query GIO flags");
    assert!(flags.status.success(), "GIO development files required");
    let status = Command::new(env::var_os("CC").unwrap_or_else(|| "cc".into()))
        .args(["-std=gnu11", "-O2", "-Wall", "-Wextra", "-o"])
        .arg(gvfs)
        .arg("src/kindle_gvfs.c")
        .args(String::from_utf8(flags.stdout).unwrap().split_whitespace())
        .status()
        .expect("compile GVfs helper");
    assert!(status.success(), "failed to build GVfs helper");
    println!("cargo:rustc-env=HANNI_MTP_BUILD={}", out.display());
}

fn print_helper() {
    println!("cargo:rerun-if-changed=src/print.cpp");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", "Qt6Gui"])
        .output();
    if env::var("TARGET") != env::var("HOST") || !matches!(&flags,Ok(f) if f.status.success()) {
        println!("cargo:warning=hanni-print unavailable: Qt6Gui development files required");
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("hanni-print");
    let status = Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
        .args(["-std=c++20", "-O2", "-fPIC", "-Wall", "-Wextra"])
        .args(["src/print.cpp", "-o"])
        .arg(&out)
        .args(
            String::from_utf8(flags.unwrap().stdout)
                .unwrap()
                .split_whitespace(),
        )
        .status()
        .expect("compile print helper");
    assert!(status.success(), "failed to build print helper");
    println!("cargo:rustc-env=HANNI_PRINT_BUILD={}", out.display());
}

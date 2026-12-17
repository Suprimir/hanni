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
    println!("cargo:rerun-if-changed=src/helper_io.h");
    println!("cargo:rerun-if-env-changed=CC");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "linux" {
        return;
    }
    renderer(
        "publisher",
        "Qt6WebEngineWidgets",
        "hanni-layout",
        "HANNI_PUBLISHER_BUILD",
    );
    println!("cargo:rerun-if-changed=src/print.cpp");
    if std::path::Path::new("src/print.cpp").is_file() {
        renderer("print", "Qt6Gui", "hanni-print", "HANNI_PRINT_BUILD");
    }
    renderer("comic", "libarchive", "hanni-comic", "HANNI_COMIC_BUILD");
    renderer("pdf", "poppler-qt6", "hanni-pdf", "HANNI_PDF_BUILD");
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

fn renderer(source: &str, package: &str, binary: &str, key: &str) {
    println!("cargo:rerun-if-changed=src/{source}.cpp");
    println!("cargo:rerun-if-env-changed=CXX");
    let flags = Command::new("pkg-config")
        .args(["--cflags", "--libs", package, "Qt6Gui"])
        .output();
    if env::var("TARGET") != env::var("HOST") || !matches!(&flags,Ok(f) if f.status.success()) {
        println!("cargo:warning={binary} unavailable: {package} development files required");
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(binary);
    let status = Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
        .args([
            "-std=c++20",
            "-O2",
            "-fPIC",
            "-Wall",
            "-Wextra",
            &format!("src/{source}.cpp"),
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
    println!("cargo:rustc-env={key}={}", out.display());
}

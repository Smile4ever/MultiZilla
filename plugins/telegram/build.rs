fn main() {
    tdlib();

    // Windows gives the main thread only 1 MB of stack; TDLib's big update types and the
    // less optimised quick build overflowed that in MultiZilla before Telegram moved here.
    // 8 MB, as on Linux.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
}

/// TDLib (tdjson): the prebuilt library for this platform (feature tdlib-download) or an
/// unpacked one in LOCAL_TDLIB_PATH (feature tdlib-local), linked statically or not.
///
/// tdlib_rs downloads and unpacks the whole TDLib archive every time this script runs. So
/// the download happens once: after that the unpacked copy in OUT_DIR is linked as it is,
/// with the same lines tdlib_rs prints. tools/build-plugins.mjs copies tdjson.dll (and the
/// OpenSSL and zlib DLLs) from OUT_DIR/tdlib/bin next to the program when it isn't static.
fn tdlib() {
    let feature = |f: &str| std::env::var_os(format!("CARGO_FEATURE_{f}")).is_some();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("tdlib");
    let done = out.join(".multizilla-complete");
    if !feature("TDLIB_DOWNLOAD") || !done.is_file() {
        tdlib_rs::build::build(None);
        if feature("TDLIB_DOWNLOAD") {
            let _ = std::fs::write(&done, "unpacked by tdlib_rs; build.rs links it without downloading again\n");
        }
        return;
    }
    println!("cargo:rerun-if-env-changed=LOCAL_TDLIB_PATH");
    println!("cargo:rerun-if-changed=build.rs");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    let lib = out.join("lib");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:include={}", out.join("include").display());
    if feature("TDLIB_STATIC") {
        let ext: &[&str] = if os == "windows" { &["libssl", "libcrypto", "zlib"] } else { &["ssl", "crypto", "z"] };
        let td = [
            "tdactor", "tdapi", "tdclient", "tdcore", "tddb", "tde2e", "tdjson_private", "tdjson_static", "tdmtproto",
            "tdnet", "tdsqlite", "tdutils",
        ];
        for name in td.iter().chain(ext) {
            println!("cargo:rustc-link-lib=static={name}");
        }
        let system: &[&str] = match os.as_str() {
            "windows" => &["psapi", "Normaliz", "Crypt32"],
            "linux" | "macos" => &["c++", "c++abi"],
            "android" => &["static=c++_static"],
            _ => &[],
        };
        for name in system {
            println!("cargo:rustc-link-lib={name}");
        }
    } else {
        if os == "windows" {
            println!("cargo:rustc-link-search=native={}", out.join("bin").display());
        }
        println!("cargo:rustc-link-lib=dylib=tdjson");
        if os != "windows" {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib.display());
        }
    }
}

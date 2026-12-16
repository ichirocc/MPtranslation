//! Builds llama.cpp (static) and the C shim over llama.h.
//!
//! LLAMA_CPP_DIR: llama.cpp source tree (default ../third_party/llama.cpp).
//! LLAMA_LIB_DIR: optional folder with already built static libraries
//!                (llama, ggml, ggml-base, ggml-cpu); skips the CMake build.
//! MAGI_CHECK_ONLY: skip all native code (for `cargo check` only; cannot link).
use std::env;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = env::var("LLAMA_CPP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest.join("../third_party/llama.cpp"));
    println!("cargo:rerun-if-env-changed=LLAMA_CPP_DIR");
    println!("cargo:rerun-if-env-changed=LLAMA_LIB_DIR");
    println!("cargo:rerun-if-changed=shim/llama_shim.c");
    println!("cargo:rerun-if-env-changed=MAGI_CHECK_ONLY");
    // `cargo check` of the Rust code for another target (e.g. Windows from
    // Linux) without a C toolchain for it: skip the native parts.
    if env::var_os("MAGI_CHECK_ONLY").is_some() {
        return;
    }
    if !src.join("include/llama.h").exists() {
        panic!(
            "llama.cpp not found at {} (set LLAMA_CPP_DIR)",
            src.display()
        );
    }
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();

    let lib_dirs: Vec<PathBuf> = if let Ok(d) = env::var("LLAMA_LIB_DIR") {
        find_lib_dirs(Path::new(&d))
    } else {
        let mut cfg = cmake::Config::new(&src);
        cfg.define("BUILD_SHARED_LIBS", "OFF")
            .define("GGML_NATIVE", "OFF")
            .define("GGML_OPENMP", "OFF")
            .define("GGML_AVX2", "ON")
            .define("GGML_FMA", "ON")
            .define("GGML_F16C", "ON")
            .define("GGML_AVX512", "OFF")
            .define("GGML_AVX512_VBMI", "OFF")
            .define("GGML_AVX512_VNNI", "OFF")
            .define("GGML_CUDA", "OFF")
            .define("GGML_VULKAN", "OFF")
            .define("LLAMA_BUILD_TESTS", "OFF")
            .define("LLAMA_BUILD_EXAMPLES", "OFF")
            .define("LLAMA_BUILD_TOOLS", "OFF")
            .define("LLAMA_BUILD_SERVER", "OFF")
            .define("LLAMA_BUILD_COMMON", "OFF")
            .define("LLAMA_BUILD_APP", "OFF")
            .define("LLAMA_BUILD_HTML", "OFF")
            .define("LLAMA_CURL", "OFF")
            .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON")
            .profile("Release")
            .build_target("llama");
        if target_os == "windows" {
            // Same CRT as Rust (/MD), AVX2 like the previous C++ build.
            cfg.define("CMAKE_MSVC_RUNTIME_LIBRARY", "MultiThreadedDLL");
        }
        let out = cfg.build();
        find_lib_dirs(&out.join("build"))
    };
    for d in &lib_dirs {
        println!("cargo:rustc-link-search=native={}", d.display());
    }
    for l in ["llama", "ggml", "ggml-cpu", "ggml-base"] {
        println!("cargo:rustc-link-lib=static={l}");
    }

    cc::Build::new()
        .file("shim/llama_shim.c")
        .include(src.join("include"))
        .include(src.join("ggml/include"))
        // The shim uses the same llama.h calls as the former C++ core; some are
        // marked deprecated in this llama.cpp release but still supported.
        .flag_if_supported("-Wno-deprecated-declarations")
        .flag_if_supported("/wd4996")
        .compile("magi_llama_shim");

    match target_os.as_str() {
        "windows" => {
            println!("cargo:rustc-link-lib=advapi32");
        }
        "macos" => println!("cargo:rustc-link-lib=c++"),
        _ => {
            println!("cargo:rustc-link-lib=stdc++");
            println!("cargo:rustc-link-lib=m");
        }
    }
}

/// Every folder under `root` that holds one of the llama/ggml static libraries.
fn find_lib_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Some(n) = p.file_name().and_then(|n| n.to_str()) {
                let lib = ["llama", "ggml", "ggml-base", "ggml-cpu"]
                    .iter()
                    .any(|l| n == format!("lib{l}.a") || n == format!("{l}.lib"));
                if lib && !dirs.contains(&d) {
                    dirs.push(d.clone());
                }
            }
        }
    }
    if dirs.is_empty() {
        panic!("no llama.cpp static libraries under {}", root.display());
    }
    dirs
}

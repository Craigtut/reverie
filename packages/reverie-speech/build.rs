use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(speech_native)");
    if env::var_os("CARGO_FEATURE_ASR").is_none() {
        return;
    }
    if !matches!(
        env::var("CARGO_CFG_TARGET_OS").unwrap().as_str(),
        "macos" | "ios" | "windows" | "android"
    ) {
        return;
    }
    println!("cargo:rustc-cfg=speech_native");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" | "ios" => apple(out.join("swift")),
        "android" => {
            // transcribe-cpp-sys 0.6 requests Linux library names. Bionic provides
            // pthread in libc and the NDK provides LLVM's static C++ runtime.
            std::fs::write(out.join("libpthread.so"), "INPUT(-lc)\n").unwrap();
            std::fs::write(out.join("libstdc++.so"), "GROUP(-lc++_static -lc++abi)\n").unwrap();
            println!("cargo:rustc-link-search=native={}", out.display());
        }
        _ => {}
    }
}

fn xcrun(args: &[&str]) -> PathBuf {
    let result = Command::new("xcrun").args(args).output().unwrap();
    assert!(result.status.success());
    PathBuf::from(String::from_utf8(result.stdout).unwrap().trim())
}

fn apple(scratch: PathBuf) {
    println!("cargo:rerun-if-changed=apple/Sources");
    println!("cargo:rerun-if-changed=apple/Package.swift");
    println!("cargo:rerun-if-changed=apple/Package.resolved");
    let target = env::var("TARGET").unwrap();
    let (sdk, triple) = match target.as_str() {
        "aarch64-apple-ios" => ("iphoneos", "arm64-apple-ios17.0"),
        "aarch64-apple-ios-sim" => ("iphonesimulator", "arm64-apple-ios17.0-simulator"),
        "x86_64-apple-ios" => ("iphonesimulator", "x86_64-apple-ios17.0-simulator"),
        "aarch64-apple-darwin" => ("macosx", "arm64-apple-macosx14.0"),
        _ => ("macosx", "x86_64-apple-macosx14.0"),
    };
    let sdk_path = xcrun(&["--sdk", sdk, "--show-sdk-path"]);
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    println!("cargo:rerun-if-env-changed=SWIFT_EXEC");
    let mut swift = Command::new("swift");
    // Xcode exports an iOS SDKROOT to Rust. Package.swift must execute on
    // the Mac before --sdk can select the target SDK for the library.
    swift.env_remove("SDKROOT").env_remove("PLATFORM_NAME");
    swift
        .args(["build", "--package-path", "apple", "--scratch-path"])
        .arg(&scratch)
        .args(["-c", "release", "--triple", triple, "--sdk"])
        .arg(&sdk_path);
    let status = swift.args(["--product", "ReverieNano"]).status().unwrap();
    assert!(status.success(), "could not build the FluidAudio bridge");
    let swift_lib = xcrun(&["--find", "swiftc"])
        .parent()
        .unwrap()
        .join("../lib/swift")
        .join(sdk);
    // Different SwiftPM build systems can leave two release directories in
    // the same scratch tree. Only the active toolchain knows which it built.
    let output = swift.arg("--show-bin-path").output().unwrap();
    assert!(
        output.status.success(),
        "could not locate the Swift build products"
    );
    let libs = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    assert!(
        libs.join("libReverieNano.a").is_file(),
        "missing Swift bridge in {}",
        libs.display()
    );
    for path in [libs, swift_lib, sdk_path.join("usr/lib/swift")] {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    println!("cargo:rustc-link-lib=static=ReverieNano");
    println!("cargo:rustc-link-lib=c++");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

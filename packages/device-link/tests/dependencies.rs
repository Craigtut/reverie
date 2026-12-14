//! Check the resolved feature graph, including indirect feature activation.
#[test]
fn i8_i13_unified_features_and_package_boundary() {
    let graph = std::process::Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "tree",
            "--offline",
            "--locked",
            "--all-features",
            "-p",
            "device-link",
            "--prefix",
            "none",
            "--format",
            "{p} [{f}]",
        ])
        .output()
        .unwrap();
    assert!(graph.status.success());
    let tree = std::str::from_utf8(&graph.stdout).unwrap();
    for package in [
        "iroh v1.7.0 [tls-ring,tls-ring-ml-kem]",
        "noq v1.7.0 [ring,ring-ml-kem,runtime-tokio,rustls]",
    ] {
        assert!(tree.lines().any(|row| row == package));
    }
    for name in [
        "reverie-",
        "tauri",
        "portmapper",
        "rusqlite",
        "libsqlite",
        "wry ",
        "winit ",
    ] {
        assert!(!tree.lines().any(|row| row.starts_with(name)));
    }
}

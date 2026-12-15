"""Check I13 diagnostics even on stable rustdoc, which ignores error codes."""

import json
from pathlib import Path
import re
import subprocess
import tempfile

root = Path(__file__).resolve().parents[3]
source = (root / "packages/device-link/src/lib.rs").read_text()
examples = re.findall(r"^//! ```compile_fail(?:,(E\d+))?\n(.*?)^//! ```$", source, re.M | re.S)
if len(examples) != 8 or any(not code for code, _ in examples):
    raise SystemExit("Expected eight I13 examples with explicit compiler error codes")

build = subprocess.run(
    ["cargo", "build", "--locked", "-p", "device-link", "--message-format=json"],
    cwd=root, stdout=subprocess.PIPE, text=True, check=True,
)
# Cargo's intermediate layout changed in 1.100. Follow the actual compiler
# artifacts so rustc also finds dependencies in a separate build directory.
artifacts = [a for a in map(json.loads, build.stdout.splitlines()) if a["reason"] == "compiler-artifact"]
dependency_dirs = sorted({
    Path(name).parent
    for artifact in artifacts
    for name in artifact["filenames"]
    if name.endswith((".rlib", ".rmeta")) or "proc-macro" in artifact["target"]["kind"]
})
search_paths = [arg for directory in dependency_dirs for arg in ("-L", f"dependency={directory}")]
(library,) = (
    Path(name)
    for artifact in artifacts
    if artifact.get("target", {}).get("name") == "device_link"
    for name in artifact["filenames"] if name.endswith(".rlib")
)
with tempfile.TemporaryDirectory() as out:
    for expected, snippet in examples:
        code = re.sub(r"^//! ?", "", snippet, flags=re.M)
        result = subprocess.run(
            ["rustc", "--edition=2024", "--crate-type=lib", "--emit=metadata",
             "--error-format=json", "--out-dir", out, *search_paths,
             "--extern", f"device_link={library}", "-"],
            input=code, capture_output=True, text=True, cwd=root,
        )
        errors = [
            d["code"]["code"] for d in map(json.loads, result.stderr.splitlines())
            if d["level"] == "error" and d.get("code")
        ]
        if result.returncode != 1 or errors != [expected]:
            raise SystemExit(f"{code}Expected {expected}, got {errors}\n{result.stderr}")
        print(code.split("(")[0], expected)

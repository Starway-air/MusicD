//! Generate and verify one WBD1 patch. The release job consumes stdout as JSON.
use anyhow::{Context, Result, ensure};
use musicdesk::delta::{apply_patch, create_patch, sha256_hex};
use serde_json::json;
use std::{env, fs, io::Write, path::PathBuf};

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [base, target, output] = args.as_slice() else {
        anyhow::bail!("usage: delta_gen <old.exe> <new.exe> <output.wbd>");
    };
    for file in [base, target] {
        ensure!(
            fs::metadata(file)?.len() <= 512 * 1024 * 1024,
            "EXE too large"
        );
    }
    let old = fs::read(base).context("opening previous release")?;
    let new = fs::read(target).context("opening target release")?;
    ensure!(
        old.starts_with(b"MZ") && new.starts_with(b"MZ"),
        "expected Windows EXE files"
    );
    let base_sha = sha256_hex(&old);
    let target_sha = sha256_hex(&new);
    let patch = create_patch(&old, &new)?;
    ensure!(
        apply_patch(&patch, &old, &base_sha, new.len() as u64, &target_sha)? == new,
        "patch roundtrip failed"
    );
    let mut file = fs::File::create_new(output)?;
    file.write_all(&patch)?;
    file.sync_all()?;
    println!(
        "{}",
        json!({
            "base_sha256": base_sha, "target_sha256": target_sha,
            "size": patch.len(), "sha256": sha256_hex(&patch),
        })
    );
    Ok(())
}

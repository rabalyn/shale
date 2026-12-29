//! The build id of a development build (EXT-281, #1076): a hash of this crate's sources, so a host and a helper
//! built from different sources of the protocol can tell. It needs no git and no crate: FNV-1a over the files
//! below `src/` in sorted order, each with its path.

use std::fs;
use std::path::{Path, PathBuf};

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn feed(hash: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *hash ^= u64::from(*b);
        *hash = hash.wrapping_mul(FNV_PRIME);
    }
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    files(&root.join("src"), &mut all);
    all.push(root.join("Cargo.toml"));
    let mut named: Vec<(String, PathBuf)> = all.into_iter().map(|p| (p.strip_prefix(&root).unwrap_or(&p).to_string_lossy().replace('\\', "/"), p)).collect();
    named.sort();
    let mut hash = FNV_OFFSET;
    for (name, path) in &named {
        feed(&mut hash, name.as_bytes());
        feed(&mut hash, &[0]);
        feed(&mut hash, &fs::read(path).unwrap_or_default());
        feed(&mut hash, &[0]);
    }
    println!("cargo:rustc-env=SHALE_SSP_BUILD_ID={hash:016x}");
}

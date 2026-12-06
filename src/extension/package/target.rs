//! The system a package is built for: the `<os>-<arch>` of its file name (EXT-026), and the Rust target triples a
//! manifest may name for it. A value, so every system is tested on any system.

use crate::update::kind::Os;

/// The processors there are builds for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Arm64,
}

/// `<os>-<arch>`, as the file name of a package says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub os: Os,
    pub arch: Arch,
}

impl Target {
    /// The system this copy of Shale runs on, or none for a processor there are no packages for.
    pub fn current() -> Option<Target> {
        let arch = if cfg!(target_arch = "x86_64") {
            Arch::X86_64
        } else if cfg!(target_arch = "aarch64") {
            Arch::Arm64
        } else {
            return None;
        };
        Some(Target { os: Os::current(), arch })
    }

    /// `linux-x86_64`, `linux-arm64`, `macos-arm64`, `windows-x86_64`.
    #[cfg(test)]
    pub fn name(self) -> String {
        let os = match self.os {
            Os::Linux => "linux",
            Os::Mac => "macos",
            Os::Windows => "windows",
        };
        let arch = match self.arch {
            Arch::X86_64 => "x86_64",
            Arch::Arm64 => "arm64",
        };
        format!("{os}-{arch}")
    }

    /// The target of a name from [`Target::name`]; anything else (a system of a future Shale) is none.
    #[cfg(test)]
    pub fn parse(name: &str) -> Option<Target> {
        let (os, arch) = name.split_once('-')?;
        let os = match os {
            "linux" => Os::Linux,
            "macos" => Os::Mac,
            "windows" => Os::Windows,
            _ => return None,
        };
        let arch = match arch {
            "x86_64" => Arch::X86_64,
            "arm64" => Arch::Arm64,
            _ => return None,
        };
        Some(Target { os, arch })
    }

    /// The Rust target triples that a manifest's `targets` may name for this system.
    #[cfg(test)]
    pub fn triples(self) -> &'static [&'static str] {
        match (self.os, self.arch) {
            (Os::Linux, Arch::X86_64) => &["x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl"],
            (Os::Linux, Arch::Arm64) => &["aarch64-unknown-linux-gnu", "aarch64-unknown-linux-musl"],
            (Os::Mac, Arch::Arm64) => &["aarch64-apple-darwin"],
            (Os::Mac, Arch::X86_64) => &["x86_64-apple-darwin"],
            (Os::Windows, Arch::X86_64) => &["x86_64-pc-windows-msvc"],
            (Os::Windows, Arch::Arm64) => &["aarch64-pc-windows-msvc"],
        }
    }

    /// The file name of the helper of add-on `id` on this system.
    pub fn helper_name(self, id: &str) -> String {
        match self.os {
            Os::Windows => format!("shale-source-{id}.exe"),
            _ => format!("shale-source-{id}"),
        }
    }

    /// Whether packages are downloaded for this system (EXT-036: not on macOS, where the helpers are in the app).
    #[cfg(test)]
    pub fn downloads(self) -> bool {
        self.os != Os::Mac
    }
}

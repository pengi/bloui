// SPDX-License-Identifier: GPL-2.0-only
//! Size metrics.

use std::ops::{Add, AddAssign, Sub};

/// Which size to look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Metric {
    /// Every byte once, wherever it is.
    #[default]
    Size,
    /// Bytes in the file.
    File,
    /// Bytes allocated at runtime.
    Memory,
    /// Allocated bytes with content: what goes into flash.
    Load,
}

impl Metric {
    pub const ALL: [Metric; 4] = [Metric::Size, Metric::File, Metric::Memory, Metric::Load];

    pub fn name(self) -> &'static str {
        match self {
            Metric::Size => "size",
            Metric::File => "file",
            Metric::Memory => "memory",
            Metric::Load => "load",
        }
    }

    pub fn from_name(name: &str) -> Option<Metric> {
        match name {
            "size" => Some(Metric::Size),
            "file" => Some(Metric::File),
            "memory" | "mem" | "vm" => Some(Metric::Memory),
            "load" => Some(Metric::Load),
            _ => None,
        }
    }
}

/// The size of something in every [`Metric`]. Every byte is in the file, in
/// memory, or both; the ones in both are `load`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Sizes {
    pub file: u64,
    pub memory: u64,
    pub load: u64,
}

impl Sizes {
    pub fn get(self, metric: Metric) -> u64 {
        match metric {
            Metric::Size => self.size(),
            Metric::File => self.file,
            Metric::Memory => self.memory,
            Metric::Load => self.load,
        }
    }

    /// Every byte once.
    pub fn size(self) -> u64 {
        // A difference of sizes can have more `load` than the other two.
        (self.file + self.memory).saturating_sub(self.load)
    }

    pub fn is_zero(self) -> bool {
        self == Sizes::default()
    }
}

impl Add for Sizes {
    type Output = Sizes;
    fn add(self, o: Sizes) -> Sizes {
        Sizes {
            file: self.file + o.file,
            memory: self.memory + o.memory,
            load: self.load + o.load,
        }
    }
}

impl AddAssign for Sizes {
    fn add_assign(&mut self, o: Sizes) {
        *self = *self + o;
    }
}

impl Sub for Sizes {
    type Output = Sizes;
    /// Saturating, so "removed" stays non-negative.
    fn sub(self, o: Sizes) -> Sizes {
        Sizes {
            file: self.file.saturating_sub(o.file),
            memory: self.memory.saturating_sub(o.memory),
            load: self.load.saturating_sub(o.load),
        }
    }
}

/// `999`, `1.00Ki`, `12.3Ki`, `123Ki`, `1.20Mi`.
pub fn human(v: u64) -> String {
    if v < 1024 {
        return v.to_string();
    }
    let units = ["Ki", "Mi", "Gi", "Ti"];
    let mut f = v as f64 / 1024.0;
    let mut u = 0;
    while f >= 1024.0 && u + 1 < units.len() {
        f /= 1024.0;
        u += 1;
    }
    if f < 10.0 {
        format!("{f:.2}{}", units[u])
    } else if f < 100.0 {
        format!("{f:.1}{}", units[u])
    } else {
        format!("{f:.0}{}", units[u])
    }
}

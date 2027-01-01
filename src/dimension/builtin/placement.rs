// SPDX-License-Identifier: GPL-2.0-only
//! Where each byte ends up on the target, from the program headers.

use super::simple_create;
use crate::Result;
use crate::dimension::{Dimension, DimensionFactory, Labeling};
use crate::model::{AddrSpace, Binary, Chunk, Interner, Label, Overlap, SegmentKind};

const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;

pub struct PlacementDim;

impl DimensionFactory for PlacementDim {
    fn id(&self) -> &'static str {
        "placement"
    }
    fn name(&self) -> &'static str {
        "placement"
    }
    fn description(&self) -> &'static str {
        "Where each byte ends up: flash, flash > RAM (copied at startup), RAM or \
         not loaded; for host programs image, image > memory, memory or not loaded"
    }
    simple_create!();
}

/// The names of the places a byte can be in.
struct Names {
    stored: &'static str,
    copied: &'static str,
    zeroed: &'static str,
}

const FIRMWARE: Names = Names {
    stored: "flash",
    copied: "flash > RAM",
    zeroed: "RAM",
};

const HOSTED: Names = Names {
    stored: "image",
    copied: "image > memory",
    zeroed: "memory",
};

const NOT_LOADED: &str = "not loaded";

impl Names {
    /// A program that an operating system loads has an interpreter or a
    /// dynamic section; its memory is not split into flash and RAM.
    fn of(bin: &Binary) -> &'static Names {
        let hosted = bin
            .segments
            .iter()
            .any(|s| matches!(s.kind, SegmentKind::Other(PT_DYNAMIC | PT_INTERP)));
        if hosted { &HOSTED } else { &FIRMWARE }
    }

    fn place(&self, c: &Chunk) -> &'static str {
        match (c.vma, c.file) {
            (None, _) => NOT_LOADED,
            (Some(_), None) => self.zeroed,
            (Some(vma), Some(_)) if c.lma.is_some_and(|lma| lma != vma) => self.copied,
            (Some(_), Some(_)) => self.stored,
        }
    }
}

impl Dimension for PlacementDim {
    fn label(&self, bin: &Binary, interner: &mut Interner) -> Result<Labeling> {
        let names = Names::of(bin);
        let mut l = Labeling::new(
            Overlap::FirstWins,
            Label::single(interner.intern(NOT_LOADED)),
        );
        for c in bin.chunks.chunks().iter().filter(|c| !c.free) {
            let label = Label::single(interner.intern(names.place(c)));
            l.push(AddrSpace::Unified, c.unified, label);
        }
        Ok(l)
    }
}

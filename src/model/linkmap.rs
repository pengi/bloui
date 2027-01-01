// SPDX-License-Identifier: GPL-2.0-only
//! What a linker map file says about a binary. The parsers are in the
//! `linkmap` module.

use crate::param::parse_size;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A memory region (from a linker script's `MEMORY`, or entered by hand).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryRegion {
    pub name: String,
    #[serde(with = "address")]
    pub origin: u64,
    #[serde(with = "address")]
    pub length: u64,
    /// Like `rx`; may be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub attrs: String,
}

impl MemoryRegion {
    pub fn span(&self) -> super::Span {
        super::Span::at(self.origin, self.length)
    }
}

/// `NAME:ORIGIN:LENGTH[:ATTRS]`, like `FLASH:0x08000000:64K`.
impl std::str::FromStr for MemoryRegion {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let parts: Vec<&str> = text.split(':').collect();
        let (name, origin, length, attrs) = match parts[..] {
            [name, origin, length] => (name, origin, length, ""),
            [name, origin, length, attrs] => (name, origin, length, attrs),
            _ => ("", "", "", ""),
        };
        match (parse_size(origin), parse_size(length)) {
            (Some(origin), Some(length)) if !name.is_empty() => Ok(MemoryRegion {
                name: name.into(),
                origin,
                length,
                attrs: attrs.into(),
            }),
            _ => Err(Error::Other(format!(
                "bad memory region '{text}': expected NAME:ORIGIN:LENGTH"
            ))),
        }
    }
}

/// Addresses and lengths in project files: hexadecimal text (TOML integers
/// are signed, so they can't hold every address), read also from integers
/// and sizes such as `"64K"`.
mod address {
    use super::parse_size;
    use serde::{Deserializer, Serializer, de};

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&format_args!("{v:#x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        struct Address;
        impl de::Visitor<'_> for Address {
            type Value = u64;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an address or size like 4096, \"0x1000\" or \"4K\"")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<u64, E> {
                Ok(v)
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<u64, E> {
                u64::try_from(v).map_err(|_| E::invalid_value(de::Unexpected::Signed(v), &self))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<u64, E> {
                parse_size(v).ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
            }
        }
        d.deserialize_any(Address)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputSection {
    pub name: String,
    pub addr: u64,
    pub size: u64,
    pub load_addr: Option<u64>,
}

/// An input section placed in an output section, or `*fill*` padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSection {
    /// Index into [`LinkMap::outputs`].
    pub output: usize,
    /// Like `.text.uart_init`; `*fill*` for padding.
    pub name: String,
    pub addr: u64,
    pub size: u64,
    /// Index into [`LinkMap::objects`]. `None` for fill.
    pub object: Option<usize>,
}

impl InputSection {
    pub fn is_fill(&self) -> bool {
        self.object.is_none()
    }
}

/// An object file, as the map names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectFile {
    /// As written: `build/libhal.a(gpio.o)`.
    pub full: String,
    /// `build/libhal.a`, for archive members.
    pub archive: Option<String>,
    /// `gpio.o`, or the object's path.
    pub member: String,
}

#[derive(Clone, Debug, Default)]
pub struct LinkMap {
    pub path: PathBuf,
    pub regions: Vec<MemoryRegion>,
    pub outputs: Vec<OutputSection>,
    pub inputs: Vec<InputSection>,
    /// Input sections removed by `--gc-sections` (`output` is unused).
    pub discarded: Vec<InputSection>,
    pub objects: Vec<ObjectFile>,
}

impl LinkMap {
    pub fn output(&self, name: &str) -> Option<&OutputSection> {
        self.outputs.iter().find(|o| o.name == name)
    }
}

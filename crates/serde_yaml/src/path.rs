//! The path to the current value in the input, like `dependencies.serde.typo1` (ported from serde_yaml 0.9.34, (c) David
//! Tolnay, MIT OR Apache-2.0).

use std::fmt::{self, Display};

#[derive(Copy, Clone)]
pub(crate) enum Path<'a> {
    Root,
    Seq { parent: &'a Path<'a>, index: usize },
    Map { parent: &'a Path<'a>, key: &'a str },
    Alias { parent: &'a Path<'a> },
    Unknown { parent: &'a Path<'a> },
}

impl Display for Path<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        struct Parent<'a>(&'a Path<'a>);

        impl Display for Parent<'_> {
            fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                match self.0 {
                    Path::Root => Ok(()),
                    path => write!(formatter, "{path}."),
                }
            }
        }

        match self {
            Path::Root => formatter.write_str("."),
            Path::Seq { parent, index } => write!(formatter, "{parent}[{index}]"),
            Path::Map { parent, key } => write!(formatter, "{}{key}", Parent(parent)),
            Path::Alias { parent } => write!(formatter, "{parent}"),
            Path::Unknown { parent } => write!(formatter, "{}?", Parent(parent)),
        }
    }
}

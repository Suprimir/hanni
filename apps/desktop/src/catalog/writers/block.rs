//! The text of a book, as Hanni sends it to `hanni-print`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Block {
    Heading(u8, Vec<Run>),
    Para {
        runs: Vec<Run>,
        indent: u8,
        quote: bool,
    },
    Pre(String),
    Image {
        id: usize,
        alt: String,
    },
    Rule,
}

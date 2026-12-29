//! The text of a book, as Hanni sends it to `hanni-print`.
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    /// Index in the list of internal destinations sent to the PDF helper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<usize>,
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

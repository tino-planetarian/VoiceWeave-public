//! What is done to a transcript by rule: marks where the speaker made no pause
//! (`punctuate`), marks where parts meet (`tidy`), blank lines (`paragraphs`), and words
//! nobody meant to write (`cleanup`). No other letter ever changes.

mod cleanup;
mod paragraphs;
mod punctuate;
mod tidy;

pub use cleanup::{collapse_repeats, remove_fillers, remove_subtitle_tail};
pub use paragraphs::paragraphs;
pub use punctuate::{ends_politely, punctuate};
pub use tidy::{close_final, tidy_marks};

const MARKS: [char; 6] = ['、', '。', '？', '！', '?', '!'];

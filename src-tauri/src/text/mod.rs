//! What is done to a recognized text by rule, without any AI, and the words the user
//! registered. `pipeline::text` applies the steps in their order.

pub mod candidates;
pub(crate) mod corrections;
pub(crate) mod dictionary;
pub mod glossary;
pub mod postprocess;
pub(crate) mod spoken;

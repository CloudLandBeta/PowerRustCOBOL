// Vendored from markdownify 0.3.10 (https://github.com/Skardyy/mcat), MIT,
// Copyright (c) 2025 Meron Bossin; see ../LICENSE. Trimmed to the modules
// cobolt-docs calls; `parse_text` is the published crate's, unchanged.

pub mod docx;
pub mod error;
pub mod opendoc;
pub mod sheets;

use crate::error::ParsingError;

fn parse_text(content: impl AsRef<[u8]>) -> Result<String, ParsingError> {
    let bytes = content.as_ref();
    let (res, encoding_used, had_errors) = encoding_rs::UTF_8.decode(bytes);
    if had_errors {
        return Err(ParsingError::ParsingError(format!(
            "Failed to decode using {:?}",
            encoding_used
        )));
    }

    Ok(res.into_owned())
}

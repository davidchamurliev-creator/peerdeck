use std::io::{Cursor, Read};

use opendepot_spec::CatalogDocument;

use crate::error::P2pError;

const ZSTD_COMPRESSION_LEVEL: i32 = 3;
const MAX_DECOMPRESSED_CATALOG_BYTES: usize = 64 * 1024 * 1024;

pub fn compress_catalog(catalog: &CatalogDocument) -> Result<Vec<u8>, P2pError> {
    let json_bytes = serde_json::to_vec(catalog)?;
    let compressed = zstd::encode_all(Cursor::new(json_bytes), ZSTD_COMPRESSION_LEVEL)?;
    Ok(compressed)
}

pub fn decompress_catalog(bytes: &[u8]) -> Result<CatalogDocument, P2pError> {
    let decoder = zstd::stream::Decoder::new(Cursor::new(bytes))?;
    let mut limited = decoder.take((MAX_DECOMPRESSED_CATALOG_BYTES + 1) as u64);
    let mut out = Vec::new();
    limited.read_to_end(&mut out)?;
    if out.len() > MAX_DECOMPRESSED_CATALOG_BYTES {
        return Err(P2pError::CatalogTooLarge(MAX_DECOMPRESSED_CATALOG_BYTES));
    }
    let catalog = serde_json::from_slice(&out)?;
    Ok(catalog)
}

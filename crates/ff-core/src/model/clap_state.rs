use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serializer, de::Error};

const LIMIT: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "CLAP state exceeds 16 MiB";

#[expect(clippy::ref_option, reason = "Serde passes a reference to the field")]
pub(super) fn serialize<S: Serializer>(
    state: &Option<Arc<[u8]>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_str(&base64::display::Base64Display::new(
        state.as_deref().expect("absent state is skipped"),
        &STANDARD,
    ))
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Arc<[u8]>>, D::Error> {
    let encoded = String::deserialize(deserializer)?;
    if encoded.len() > LIMIT.div_ceil(3) * 4 {
        return Err(D::Error::custom(TOO_LARGE));
    }
    let bytes = STANDARD.decode(encoded).map_err(D::Error::custom)?;
    if bytes.len() > LIMIT {
        return Err(D::Error::custom(TOO_LARGE));
    }
    Ok(Some(bytes.into()))
}

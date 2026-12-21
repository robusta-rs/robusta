use serde::{Deserialize, Deserializer};

/// Read `T` from the value as written, so a value of another type fails with
/// serde's `invalid type` error, which names the value found and the type
/// expected.
///
/// # Errors
///
/// Returns an error when the value does not deserialize as `T`.
pub fn deserialize_scalar<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    T::deserialize(serde_json::Value::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

use serde::{Deserialize, Deserializer};

/// Read a YAML null, written or left empty, as the value an omitted field takes.
///
/// # Errors
///
/// Returns an error when a value other than null does not deserialize as `T`.
pub fn deserialize_null_as_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    deserializer: D,
) -> Result<T, D::Error> {
    Option::<T>::deserialize(deserializer).map(Option::unwrap_or_default)
}

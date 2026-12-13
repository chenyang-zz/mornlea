use super::*;

// The rust-producer marshalling half: conversions between Godot-owned
// variants and the engine-neutral boundary copies the shared adapter
// routines consume. This code compiles with the extension and only runs
// inside the engine; the engine-free adapter tests exercise the identical
// routines through `client_core::rust_core` directly, so no dictionary
// round-trip is claimed as adapter acceptance here.

/// Converts one Godot variant into the owned boundary copy. Typed leaves
/// keep their type: booleans never become integers, floats must be finite
/// to cross, and dictionaries and arrays become owned field lists and
/// vectors.
pub(super) fn boundary_from_variant(
    variant: &Variant,
) -> Result<crate::abi::boundary::BoundaryValue, ::client_core::contracts::ClientError> {
    boundary_from_variant_at(
        variant,
        1,
        &mut crate::abi::boundary::InputConversionBudget::default(),
    )
}

pub(super) fn boundary_from_variant_at(
    variant: &Variant,
    depth: usize,
    budget: &mut crate::abi::boundary::InputConversionBudget,
) -> Result<crate::abi::boundary::BoundaryValue, ::client_core::contracts::ClientError> {
    use crate::abi::boundary::BoundaryValue;
    use ::client_core::contracts::ClientError;
    use godot::builtin::VariantType;
    budget.node(depth)?;
    match variant.get_type() {
        VariantType::NIL => Ok(BoundaryValue::Null),
        VariantType::BOOL => variant
            .try_to::<bool>()
            .map(BoundaryValue::Bool)
            .map_err(|_| ClientError::InvalidInput),
        VariantType::INT => variant
            .try_to::<i64>()
            .map(BoundaryValue::Int)
            .map_err(|_| ClientError::InvalidInput),
        VariantType::FLOAT => {
            let value = variant
                .try_to::<f64>()
                .map_err(|_| ClientError::InvalidInput)?;
            if value.is_finite() {
                Ok(BoundaryValue::Float(value))
            } else {
                Err(ClientError::InvalidInput)
            }
        }
        VariantType::STRING => {
            let text = variant
                .try_to::<GString>()
                .map_err(|_| ClientError::InvalidInput)?;
            Ok(BoundaryValue::Text(bounded_native_text(
                &text, budget, false,
            )?))
        }
        VariantType::ARRAY => {
            let array = variant
                .try_to::<VarArray>()
                .map_err(|_| ClientError::InvalidInput)?;
            budget.array(array.len())?;
            let mut items = Vec::with_capacity(array.len());
            for item in array.iter_shared() {
                items.push(boundary_from_variant_at(&item, depth + 1, budget)?);
            }
            Ok(BoundaryValue::List(items))
        }
        VariantType::DICTIONARY => {
            let dictionary = variant
                .try_to::<VarDictionary>()
                .map_err(|_| ClientError::InvalidInput)?;
            budget.dictionary(dictionary.len())?;
            let mut fields = Vec::with_capacity(dictionary.len());
            for (key, value) in dictionary.iter_shared() {
                let key = key
                    .try_to::<GString>()
                    .map_err(|_| ClientError::InvalidInput)?;
                let key = bounded_native_text(&key, budget, true)?;
                fields.push((key, boundary_from_variant_at(&value, depth + 1, budget)?));
            }
            Ok(BoundaryValue::Fields(fields))
        }
        _ => Err(ClientError::InvalidInput),
    }
}

pub(super) fn bounded_native_text(
    text: &GString,
    budget: &mut crate::abi::boundary::InputConversionBudget,
    key: bool,
) -> Result<String, ::client_core::contracts::ClientError> {
    use crate::abi::boundary::InputConversionBudget;
    use ::client_core::contracts::ClientError;
    let maximum = if key {
        InputConversionBudget::MAX_KEY_BYTES
    } else {
        InputConversionBudget::MAX_TEXT_BYTES
    };
    // Bound the UTF-32 scan first, then charge exact UTF-8 bytes before copying.
    if text.len() > maximum {
        return Err(ClientError::InvalidInput);
    }
    let bytes = text
        .chars()
        .iter()
        .map(|character| character.len_utf8())
        .sum();
    if key {
        budget.key(bytes)?;
    } else {
        budget.text(bytes)?;
    }
    Ok(text.to_string())
}

pub(super) fn boundary_from_input_batch(
    batch: &VarDictionary,
) -> Result<crate::abi::boundary::BoundaryValue, ::client_core::contracts::ClientError> {
    use ::client_core::contracts::ClientError;
    if batch.len() != 2 || !batch.contains_key("epoch") || !batch.contains_key("actions") {
        return Err(ClientError::InvalidInput);
    }
    let actions = batch
        .get("actions")
        .ok_or(ClientError::InvalidInput)?
        .try_to::<VarArray>()
        .map_err(|_| ClientError::InvalidInput)?;
    crate::abi::boundary::check_input_action_count(actions.len())?;
    boundary_from_variant(&batch.to_variant())
}

/// Only shared frames are read-only. Godot freezes containers shallowly,
/// so seal every child as it is built, before insertion into its parent.
/// Reuse the closed set of field names across records within this frame.
/// User-provided text stays in values and never enters the key table.
pub(super) fn variant_from_boundary<'v, const READ_ONLY: bool>(
    value: &'v crate::abi::boundary::BoundaryValue,
    keys: &mut std::collections::HashMap<&'v str, Variant>,
) -> Variant {
    use crate::abi::boundary::BoundaryValue;
    match value {
        BoundaryValue::Null => Variant::nil(),
        BoundaryValue::Bool(value) => Variant::from(*value),
        BoundaryValue::Int(value) => Variant::from(*value),
        BoundaryValue::Float(value) => Variant::from(*value),
        BoundaryValue::Text(value) => Variant::from(GString::from(value.as_str())),
        BoundaryValue::List(items) => {
            let mut array = VarArray::new();
            for item in items {
                array.push(&variant_from_boundary::<READ_ONLY>(item, keys));
            }
            if READ_ONLY {
                array.into_read_only()
            } else {
                array
            }
            .to_variant()
        }
        BoundaryValue::Fields(fields) => {
            let mut dictionary = VarDictionary::new();
            for (name, item) in fields {
                let value = variant_from_boundary::<READ_ONLY>(item, keys);
                if READ_ONLY {
                    let key = keys
                        .entry(name)
                        .or_insert_with(|| Variant::from(GString::from(name.as_str())));
                    dictionary.set(&*key, &value);
                } else {
                    dictionary.set(name.as_str(), &value);
                }
            }
            if READ_ONLY {
                dictionary.into_read_only()
            } else {
                dictionary
            }
            .to_variant()
        }
    }
}

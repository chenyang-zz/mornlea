use super::*;

pub(super) fn apply_projectile(
    records: &mut Vec<ProjectileRecord>,
    before: Option<&ProjectileRecord>,
    after: Option<&ProjectileRecord>,
) -> Result<(), RuleReject> {
    match (before, after) {
        (None, None) => Err(RuleReject::Wire(RejectReason::InvalidInput)),
        (None, Some(next)) => {
            if records.iter().any(|record| record.id == next.id) {
                return Err(RuleReject::StaleObservation);
            }
            if records.len() >= MAX_PROJECTILE_RECORDS {
                return Err(RuleReject::ResourceFull(Resource::RuleEffects));
            }
            records.push(next.clone());
            Ok(())
        }
        (Some(previous), next) => {
            if next.is_some_and(|record| record.id != previous.id) {
                return Err(RuleReject::Wire(RejectReason::InvalidInput));
            }
            let index = records
                .iter()
                .position(|record| record == previous)
                .ok_or(RuleReject::StaleObservation)?;
            match next {
                Some(record) => records[index] = record.clone(),
                None => {
                    records.remove(index);
                }
            }
            Ok(())
        }
    }
}

fn validate_falling_block(record: &FallingBlockRecord) -> Result<(), RuleReject> {
    if !domain::registered_block(record.block_state) {
        return Err(RuleReject::Wire(RejectReason::InvalidBlock));
    }
    let valid_hurt = record
        .hurt_per_distance
        .is_none_or(|value| value.is_finite() && value >= 0.0);
    if !valid_hurt
        || !record.hurt_max.is_finite()
        || record.hurt_max < 0.0
        || !record.fall_distance.is_finite()
        || record.fall_distance < 0.0
    {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    Ok(())
}

pub(super) fn apply_falling_block(
    records: &mut Vec<FallingBlockRecord>,
    before: Option<&FallingBlockRecord>,
    after: Option<&FallingBlockRecord>,
) -> Result<(), RuleReject> {
    match (before, after) {
        (None, None) => Err(RuleReject::Wire(RejectReason::InvalidInput)),
        (None, Some(next)) => {
            validate_falling_block(next)?;
            if records.iter().any(|record| record.id == next.id) {
                return Err(RuleReject::StaleObservation);
            }
            if records.len() >= domain::MAX_RESIDENT_FALLING_BLOCKS {
                return Err(RuleReject::ResourceFull(Resource::RuleEffects));
            }
            records.push(next.clone());
            Ok(())
        }
        (Some(previous), next) => {
            if let Some(record) = next {
                if record.id != previous.id {
                    return Err(RuleReject::Wire(RejectReason::InvalidInput));
                }
                validate_falling_block(record)?;
            }
            let index = records
                .iter()
                .position(|record| record == previous)
                .ok_or(RuleReject::StaleObservation)?;
            match next {
                Some(record) => records[index] = record.clone(),
                None => {
                    records.remove(index);
                }
            }
            Ok(())
        }
    }
}

fn validate_primed_tnt(record: &PrimedTntRecord) -> Result<(), RuleReject> {
    if !record.power.is_finite() || record.power < 0.0 {
        return Err(RuleReject::Wire(RejectReason::InvalidInput));
    }
    Ok(())
}

pub(super) fn apply_primed_tnt(
    records: &mut Vec<PrimedTntRecord>,
    before: Option<&PrimedTntRecord>,
    after: Option<&PrimedTntRecord>,
) -> Result<(), RuleReject> {
    match (before, after) {
        (None, None) => Err(RuleReject::Wire(RejectReason::InvalidInput)),
        (None, Some(next)) => {
            validate_primed_tnt(next)?;
            if records.iter().any(|record| record.id == next.id) {
                return Err(RuleReject::StaleObservation);
            }
            if records.len() >= domain::MAX_RESIDENT_PRIMED_TNT {
                return Err(RuleReject::ResourceFull(Resource::RuleEffects));
            }
            records.push(next.clone());
            Ok(())
        }
        (Some(previous), next) => {
            if let Some(record) = next {
                if record.id != previous.id {
                    return Err(RuleReject::Wire(RejectReason::InvalidInput));
                }
                validate_primed_tnt(record)?;
            }
            let index = records
                .iter()
                .position(|record| record == previous)
                .ok_or(RuleReject::StaleObservation)?;
            match next {
                Some(record) => records[index] = record.clone(),
                None => {
                    records.remove(index);
                }
            }
            Ok(())
        }
    }
}

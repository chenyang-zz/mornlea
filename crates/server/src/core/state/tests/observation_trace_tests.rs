use super::*;
use domain::BlockPos;

#[test]
fn trace_retains_missing_preimages_and_caps_distinct_cells() {
    let mut trace = ObservationTrace::default();
    let missing = BlockPos::new(0, 65, 0);
    for _ in 0..600 {
        assert!(trace.record(Dimension::OVERWORLD, missing, None));
    }
    assert_eq!(trace.cells.len(), 1);
    assert_eq!(trace.cells[&(Dimension::OVERWORLD, missing)], None);
    for x in 1..512 {
        assert!(trace.record(Dimension::OVERWORLD, BlockPos::new(x, 65, 0), None));
    }
    assert_eq!(trace.check_capacity(), Ok(()));
    assert!(!trace.record(Dimension::OVERWORLD, BlockPos::new(512, 65, 0), None));
    assert_eq!(trace.cells.len(), 512);
    assert_eq!(
        trace.check_capacity(),
        Err(RuleReject::ResourceFull(Resource::RuleEffects))
    );
    assert!(!trace.record(Dimension::OVERWORLD, missing, None));
}

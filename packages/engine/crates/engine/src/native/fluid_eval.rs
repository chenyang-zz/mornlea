use crate::fluid_eval::{EVAL_SLOTS_PER_ITEM, eval_one};
use crate::native::contracts::KernelError;
use crate::native::contracts::fluid::{FluidEvalOp, FluidWrites};

/// Largest item count the native lane accepts in one call. The legacy ABI
/// admits more; that compatibility path belongs to the ABI adapter and must
/// not weaken the bounded native contract.
pub const MAX_BATCH_ITEMS: usize = 4096;

pub struct NativeFluidEval;

impl FluidEvalOp for NativeFluidEval {
    fn evaluate(
        &self,
        items: &[[u16; EVAL_SLOTS_PER_ITEM]],
        dst: &mut [FluidWrites],
    ) -> Result<usize, KernelError> {
        if items.len() > MAX_BATCH_ITEMS {
            return Err(KernelError::InvalidInput);
        }
        if dst.len() < items.len() {
            return Err(KernelError::OutputTooSmall {
                needed: items.len(),
                available: dst.len(),
            });
        }
        for (output, item) in dst.iter_mut().zip(items) {
            *output = eval_one(item);
        }
        Ok(items.len())
    }
}
